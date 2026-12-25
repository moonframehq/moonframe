# Cabinet

Cabinet is a local file browser inspired by macOS Finder. It runs on
[Moonframe](../..) and the native `moonframe-fs` provider ([design plan](../../plans/cabinet.md)).

## Running

```bash
just app cabinet
# or after linking:
moonframe --profile cabinet
```

## Features

- **Native `fs` provider (`crates/moonframe-fs`):** off-main-thread directory
  listing, natural filename ordering, filtering across the full directory,
  hidden-files toggle, live OS directory watching, bounded file previews, and
  opening files with the OS default app (`⌘O` or `⌘↓`). Return renames.
- **Optional Player preview:** When a host connects Player, select one regular
  WAV file and choose **Play with Player** in the browser or Actions & Tools.
  The shortcut is ⌥⌘P on macOS or Ctrl+Alt+P elsewhere. The playback bar
  shows the original file and offers Stop even if a folder fails to open.
  Reloading the browser stops its preview. Closing the source window lets
  Player finish a preview that already started. Opening a file still uses
  your ordinary file handler.
- **Tabs and windows:** ⌘T opens the same folder in a new tab. Control-Tab
  and Control-Shift-Tab cycle tabs. ⌘W closes the active tab or the window
  when it is the last tab. ⌘N opens an independent window. Each tab keeps
  its history, filter, scroll position and selection. Cabinet drops stale
  selections when the listing changes. Tabs last for the window session,
  or come back after a restart in a host that keeps a
  [desktop session](../../examples/desktop-session/README.md).
- **Navigation:** type the start of a filename to select it. Use ⇧⌘G to
  enter a path or choose a folder suggestion. In an unfiltered List,
  click a disclosure arrow or use → and ← to expand and collapse folders
  in place (up to 32 open folders). Cabinet remembers view, sort, icon
  size and hidden-file settings for the last 64 folders you customize.
- **Four view modes:** Icons (`⌘1`) with thumbnails and icon-size slider,
  List (`⌘2`) with sortable columns, Miller Columns (`⌘3`) with live ancestor
  drill-down and inline preview, and Gallery (`⌘4`) with large preview stage
  and filmstrip.
- **Quick Look (Space or `⌘Y`):** modal preview overlay for images, text/code, and
  folders with keyboard stepping (`↑`/`↓`, `Esc` to close) and Open / Copy
  Path actions. On macOS with GPUI, system Quick Look also renders PDFs,
  HEIC, common camera RAW formats, movies and Office documents in this
  overlay. Rendering depends on the preview support installed on your Mac.
- **Sidebar & Chrome:** hidden title bar with traffic lights, macOS menus
  (`File`, `View`, `Go`, `Tools`, `Window`), back/forward history (`⌘[`/`⌘]`),
  enclosing folder (`⌘↑`), live folder filter, toggleable Preview/Inspector
  pane (`⇧⌘P`), clickable breadcrumb path bar, and status bar.

- **Shelf:** extend a selection with Shift+↑/↓, stage it with ⇧⌘E, then browse
  to another folder and choose Copy Here or Move Here. ⇧⌘S toggles the shelf.
- **Icons:** pinch or use the slider to resize tiles. Returning from an image
  folder can put a stack of up to three thumbnails on its icon. Move across
  the cover to scrub. Cabinet doesn't scan unseen folders for artwork.

## Moving files and getting back

- On macOS with GPUI, ⌘C puts the selected files on the system clipboard.
  Paste in Finder or use ⌘V in Cabinet to copy files from another app.
  ⌥⌘C copies full paths as text, one per line. Copying text clears the
  file selection on the clipboard. The Shelf stays private to Cabinet.
- ⌥⌘V moves the files on the clipboard into the current folder. Once a move
  is queued, Cabinet won't reuse that clipboard for another paste. Use
  Retry Unfinished for an interrupted move. Hosts without system file
  clipboard support keep ⌘C, ⌘V and ⌥⌘V local to Cabinet.
- Drag a file or selection from any view onto a folder or sidebar location.
  On macOS a drop within Cabinet moves on the same volume and copies across
  volumes. Hold Option to copy. Dropping files from another app onto a
  folder or the browser background copies them. Dragging out to another
  app offers a copy. Hover over a folder for 650 ms to open it during
  a drag. The status bar shows the operation and destination. Escape
  cancels the drag and returns to the starting folder.
- To preview a WAV in a separate window, drag it onto the
  [configured Player](../../examples/player/README.md). Use a normal drag in GPUI on
  macOS or Wayland. In Rune on macOS, hold **Option–Command** before
  starting an external drag. A plain drag or Option alone stays local.
  Rune on Wayland still requires **Play with Player**.
- On macOS with GPUI, drag a promised attachment (for example, from a
  mail client) onto **Drop attachments** in the status bar. Each promise
  gets a new private Received Files folder inside the displayed directory.
  Cabinet reports completion or failure as the sender writes the file.
  These deliveries are separate from Cabinet’s undo history.
- ⌥⌘A clears the selection. Use ⇧⌘A for Applications and ⇧⌘U for system
  Utilities on macOS.
- While copying, moving, duplicating or trashing files, Cabinet shows the
  current item, item counts and bytes copied. Cancel stops at a safe point
  and leaves finished items in place. Open Details to see each result.
  Retry Unfinished rechecks the original files and destination and skips
  completed and deliberately skipped items. A failed cross-volume cleanup
  needs manual review of both locations before any further move.
- On a name conflict, choose Keep Both for a numbered name, Skip to leave
  that item alone, or Cancel to stop the batch. Replace is available for
  distinct regular files only and sends the previous file to Trash.
  Copying into the same folder automatically picks a new name.
- Copies are assembled in a private directory on the destination volume.
  macOS copies preserve file and directory metadata. Cross-volume moves
  check the source tree before cleanup.
- ⌘Z undoes a rename, same-volume move or verified Trash operation. ⇧⌘Z
  redoes it. Creating a folder, copying, duplicating or moving across
  volumes resets the undo stack.
- Choose File > Put Back Last Batch or select items in Trash and use
  Put Back. Cabinet keeps up to 32 verified Trash batches separately from
  undo, for this session only. On macOS with GPUI it records the location
  returned by the system. Changed items, inaccessible Trash locations,
  missing original folders and occupied names prevent restoration. To
  recover a replaced file, move the new version aside first.
- On macOS with GPUI, ⌘O opens applications and packages normally. Use
  Show Package Contents to browse inside. Open With… lists registered
  applications for one launch and preserves the default. Open follows
  Finder aliases and symbolic links. ⌘R selects the original. Copy,
  rename and Trash act on the link itself. Refresh is in the File menu.
- Back and Forward restore focus when the same entry still occupies the
  saved position. In Icons, vertical arrows keep the preferred column across
  a short last row. Quick Look retains multi-selection. Rapid arrow presses
  coalesce expensive preview reads after 80 ms of quiet. Selection stays
  immediate.

## Tools

**Ask Cabinet** uses an installed ACP agent. Nothing starts until you send a
prompt. Folder path (also the working directory), listing, selection and live
MCP access are separate choices. Check the sharing controls before sending.
The agent is an external program with your OS permissions, not a sandbox.
Cabinet does not grant it filesystem writes or auto-approve permission requests.

The read-only MCP server offers `cabinet_folders`, `cabinet_list`,
`cabinet_summary`, `cabinet_select` (a query, not a UI action) and
`cabinet_compare`. Filter, page or aggregate metadata without sending every
entry to the model. The app shares only the active folder, excluding hidden
entries; comparing two different roots is not currently possible. Leaving the
folder or closing the assistant revokes live access, not previously sent data.

**Storage Map** scans the single folder selected in the browser, or the
current folder if you select a file, a symlink, several items or nothing. While the map
is open, select another folder to map it. Selecting files or symlinks, or
clearing the selection, leaves the map in place.

Click the **pin** beside the map’s close button to keep the current map while
you browse other folders or tabs. You can still drill into the map.
Unpin to follow the selection again. Closing the map or
switching tools clears the pin. **Show in Cabinet** opens the selected
folder or a file’s containing folder in the browser. The native scanner
needs no catalog index.

The other tools use Python 3. **Search Folder** and **Recent Changes**
share an opt-in local SQLite index. Index a root explicitly and
rescan to see changes; this is not a filesystem journal or a backup. **Media
Preview** uses available tools such as ffprobe, ffmpeg and sips for metadata,
waveforms and frames, not playback. **Developer** uses Git for repository
status, worktrees and diffs and can inspect dependency sizes.

## How browsing works

`app.fs.directories[path].entries` is a read-only native virtual list. Use
`#entries` and `entries[i]` inside a row builder; don't copy the collection into
a Luau table. The provider keeps the active columns plus up to 12 recent
folders (100,000 inactive entries total). Back/forward can reuse the old
listing while a worker checks the disk. Cold discovery still enumerates names
first. Large folders can show provisional rows while metadata is filled in.

Sorting, filtering, and toggling hidden files reuse the scanned entries.
Selection stays local unless a preview or active tool needs it. When files are
added, sorted or renamed, a single selection stays on the same file. If that
file was deleted or replaced, even under the same name, the selection clears.
On a volume that records no creation times, it also clears when its row moves.
Several selected files are cleared by any change to the folder. Previews and directory scans skip superseded requests;
transfers run on a separate FIFO worker. The status bar shows pending file
operations. The filter searches filenames in the current folder, not subfolders.

## Performance checks

`just thumbbench compare` measures one worker versus a bounded Rust worker
pool. `just thumbbench live` draws both competing for the same CPU;
`just thumbbench replay` plays recorded timings. These terminal grids measure
cache readiness, **not** displayed pixels. See [methodology](../../scripts/thumbbench/README.md).
The app requests bounded ranges by listing revision. Workers downsample images
and write private PNG cache files; Moonframe still loads them via `ui.image`.
A decoded texture cache and GPU upload budget remain future work.

[Cabinet vs macOS Finder](https://moonframe.dev/benchmarks/finder/) compares
click-to-highlight latency in a macOS VM. See the [timing probe and method](../../scripts/finderbench/)
and [recorded measurements](../../website/site/benchmarks/finder/) for the raw samples.

Run `just finderbench` for a release benchmark using a temporary folder of
100, 1,000, 10,000 and 100,000 files. It reports scan + sort, cached snapshot,
filter, preview and Luau selection/update times. The latter includes the real
Cabinet modules but not GPU composition, mouse dispatch or display latency.
Use `cargo test -p moonframe-fs` for the regular provider and UI regressions.
