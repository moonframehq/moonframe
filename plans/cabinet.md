# Cabinet: a local file browser inspired by macOS Finder

Cabinet lives in `apps/cabinet`. It uses a reusable native filesystem
provider (`crates/moonframe-fs`) and Moonframe's UI component library.

See the [next-generation implementation plan](cabinet-next.md) for parallel
thumbnails, animated navigation, continuous zoom and the releases that follow.

## Goals

- **Native macOS feel.** Hidden title bar with traffic lights, translucent
  sidebar (`material = "sidebar"`), standard macOS menu bar and keyboard
  shortcuts, Quick Look (`Space`), Miller columns, and system Trash.
- **Reusable primitives.** The `moonframe-fs` native provider can be used by
  any Moonframe app that needs live directory browsing, metadata, volumes,
  search, and safe file operations — not just this example.
- **120 Hz performance.** Every frame fits within 8.33 ms. All filesystem
  reads, directory watching, metadata collection, thumbnailing, and search run
  off the main thread; large folders (10k+ entries) render through virtualized
  `ui.list`; an idle window draws zero frames (FSEvents push updates, no
  polling).
- **Safe by default.** Deletions move items to the system Trash rather than
  permanently unlinking; destructive or write operations require explicit
  `writers` configuration in `provider.toml`.

## Architecture

### 1. Native provider: `crates/moonframe-fs`

The built-in `files` capability (`crates/moonframe-providers/src/files.rs`) is
intentionally sandboxed to `read`, `list`, `stat`, `write`, `mkdir`, and
`remove` without timestamps, rename/move, Trash, volume discovery, or live
watching. A dedicated native provider (`kind = "native"`, following
`moonframe-git`, `moonframe-projects`, and `moonframe-documents`) owns all
filesystem I/O on background threads.

#### Published state (`app.fs`)

```json
{
  "home": "/Users/me",
  "locations": {
    "favorites": [
      { "name": "Recents", "kind": "recents", "icon": "clock" },
      { "name": "Applications", "path": "/Applications", "icon": "grid" },
      { "name": "Desktop", "path": "/Users/me/Desktop", "icon": "monitor" },
      { "name": "Documents", "path": "/Users/me/Documents", "icon": "file-text" },
      { "name": "Downloads", "path": "/Users/me/Downloads", "icon": "download" },
      { "name": "Home", "path": "/Users/me", "icon": "home" }
    ],
    "volumes": [
      { "name": "Macintosh HD", "path": "/", "free_bytes": 128000000000, "total_bytes": 1000000000000 }
    ],
    "tags": [
      { "name": "Red", "color": "red" },
      { "name": "Orange", "color": "orange" },
      { "name": "Yellow", "color": "yellow" },
      { "name": "Green", "color": "green" },
      { "name": "Blue", "color": "blue" },
      { "name": "Purple", "color": "purple" },
      { "name": "Gray", "color": "gray" }
    ]
  },
  "directories": {
    "/Users/me/Documents": {
      "path": "/Users/me/Documents",
      "loading": false,
      "error": null,
      "free_bytes": 128000000000,
      "entries": [
        {
          "name": "Notes",
          "path": "/Users/me/Documents/Notes",
          "kind": "folder",
          "extension": null,
          "symlink": false,
          "hidden": false,
          "size": null,
          "modified": 1734200000,
          "created": 1730000000,
          "tags": ["Blue"]
        }
      ]
    }
  },
  "preview": {
    "path": "/Users/me/Documents/README.md",
    "kind": "text",
    "mime": "text/markdown",
    "size": 4210,
    "modified": 1734200000,
    "created": 1730000000,
    "text": "# Notes\n...",
    "dimensions": null
  },
  "search": {
    "query": "",
    "root": "/Users/me/Documents",
    "running": false,
    "results": []
  }
}
```

Keeping a map of watched `directories` (keyed by canonical path) lets Miller
columns, expanded tree rows, and multiple tabs share cached listings without
re-reading unchanged folders.

#### Messages accepted by `provider:fs`

- **Navigation & watching**
  - `{ watch = { paths = { "/Users/me/Documents", ... }, show_hidden = false } }`
    — sets the active watched directories (FSEvents via `notify`) and returns
    sorted entries.
  - `{ preview = path }` — loads metadata and bounded text/image/media preview
    info for the selected item off the main thread.
  - `{ search = { root = path, query = "..." } }` / `{ search_cancel = true }`
    — background recursive filename search (or `mdfind` on macOS).
- **File operations** (gated by `writers` in `provider.toml`)
  - `{ open = path }` — open with the OS default application.
  - `{ open_terminal = path }` — open a terminal at the folder.
  - `{ mkdir = { parent = path, name = "Untitled Folder" } }`
  - `{ rename = { path = path, name = "new-name" } }`
  - `{ duplicate = { paths = { ... } } }`
  - `{ copy = { sources = { ... }, dest_dir = path } }`
  - `{ move = { sources = { ... }, dest_dir = path } }`
  - `{ trash = { paths = { ... } } }` — moves to system Trash.
  - `{ set_tags = { path = path, tags = { ... } } }` — macOS Finder tags via
    xattrs.

### 2. Example app: `apps/cabinet/`

Organized by responsibility so every file stays well under the 1,000-line
limit:

```text
apps/cabinet/
├── moonframe.toml          # App manifest, keep = ["feedback"]
├── main.luau               # Window frame, macOS menus, top-level split layout
├── style.luau              # Light/dark Cabinet palette & density tokens
├── icon.png                # App icon
├── README.md               # Overview and keyboard shortcuts
├── providers/
│   └── fs/
│       └── provider.toml   # Native moonframe-fs provider config
└── mods/
    ├── state.luau          # Shared tab/history/selection/sort/clipboard helpers
    ├── sidebar.luau        # Favorites, Locations, Tags (with drop targets)
    ├── toolbar.luau        # Back/Forward, title, view switcher, sort, search
    ├── browser.luau        # Dispatches to List, Icon, Column, or Gallery view
    ├── list_view.luau      # Virtualized sortable table + disclosure folders
    ├── icon_view.luau      # Responsive icon/thumbnail grid
    ├── column_view.luau    # Miller columns with inline preview column
    ├── gallery_view.luau   # Large preview + bottom filmstrip
    ├── inspector.luau      # Right-hand preview & metadata pane
    ├── quicklook.luau      # Space-key Quick Look modal overlay
    └── statusbar.luau      # Breadcrumb path bar + item/selection/disk status
```

## UI & Feature Map

| Cabinet Area | Moonframe Primitives / Components |
| --- | --- |
| **Window & Chrome** | `titlebar = "hidden"` + traffic lights, `material = "sidebar"`, `drag = true` toolbar, native `menus` (`File`, `Edit`, `View`, `Go`, `Window`) |
| **Left Sidebar** | `sidebar`, `sidebar-section` — Favorites, Locations/Volumes, Tags; `carry`/`drop` to pin folders or move files into favorites |
| **Toolbar** | Back/Forward history, current folder name, `segmented` view switcher (Icons / List / Columns / Gallery), Sort & Action `menu`, Inspector toggle, `search-field` |
| **Tabs** | `tabs` (`Cmd+T` new tab, `Cmd+W` close tab), each tab keeping its own path, back/forward history, and selection |
| **List View** | Virtualized `ui.list` with sortable columns (Name, Date Modified, Size, Kind), expandable subfolders, multi-select (`Cmd+Click`, `Shift+Click`, `Cmd+A`) |
| **Icon View** | Responsive grid of `file-icon` and image thumbnails (`ui.image`), editable labels, icon-size slider in status bar |
| **Column View** | Horizontally scrolling Miller columns; clicking a folder opens the next column, clicking a file opens an inline preview column |
| **Gallery View** | Large top preview (`image-viewer`, `video-viewer`, `code-view`, `ui.markdown`) with a horizontal thumbnail strip below |
| **Inspector Pane** | Toggleable right pane (`Cmd+Shift+P`) showing preview, Kind, Size, Created/Modified, dimensions, tags, and Quick Actions |
| **Quick Look** | `Space` modal overlay previewing images, video, markdown, and code/text; arrow keys step through selection while open |
| **Path & Status Bar** | `breadcrumbs` (clickable + drop targets to move files up the path) and `status-bar` (item count, selected count/size, available disk space) |
| **Interactions** | `context-menu`, inline rename (`Enter`), Go to Folder (`Cmd+Shift+G`) `dialog`, `carry`/`drop` drag-and-drop (internal + external OS drops), `paste` (`Cmd+V`) |

### Standard macOS Shortcuts

| Shortcut | Action |
| --- | --- |
| `Cmd+[` / `Cmd+]` | Back / Forward |
| `Cmd+Up` / `Cmd+Down` | Enclosing folder / Open selected |
| `Cmd+1` / `2` / `3` / `4` | Icons / List / Columns / Gallery view |
| `Space` | Toggle Quick Look |
| `Enter` | Inline rename selected item |
| `Cmd+Shift+N` | New Folder |
| `Cmd+D` | Duplicate |
| `Cmd+Backspace` | Move to Trash |
| `Cmd+C` / `Cmd+V` / `Cmd+Alt+V` | Copy / Paste / Move here |
| `Cmd+Shift+.` | Toggle hidden files |
| `Cmd+Shift+P` | Toggle Preview / Inspector pane |
| `Cmd+Shift+G` | Go to Folder |
| `Cmd+T` / `Cmd+W` | New / Close tab |
| `Cmd+F` | Focus search |

## Phased Delivery Plan

### Phase 1 — Provider, Shell, and List View
- Add `crates/moonframe-fs` (read-only listing, locations/volumes, sorting,
  hidden-files toggle, FSEvents watching via `notify`, `open` with default app)
  wired behind an `fs` Cargo feature (enabled in default starter builds).
- Build `apps/cabinet` shell (`moonframe.toml`, `main.luau`, `style.luau`,
  `menus`), sidebar, toolbar (back/forward, sort, filter), virtualized List
  view, breadcrumb path bar, and status bar.
- Full keyboard navigation (`Up`/`Down`, `Cmd+Up`, `Cmd+Down`, `Cmd+[`/`]`,
  `Cmd+Shift+.`) and multi-select.

### Phase 2 — Columns, Icons, Gallery, and Quick Look
- Add Miller Columns view (`column_view.luau`) backed by multi-directory
  caching in `moonframe-fs`.
- Add Icon grid view (`icon_view.luau`) with image thumbnails and icon-size
  slider.
- Add Gallery view (`gallery_view.luau`), toggleable right Inspector/Preview
  pane (`inspector.luau`), and `Space` Quick Look overlay (`quicklook.luau`).

### Phase 3 — File Operations and macOS Polish
- Add write operations to `moonframe-fs`: `mkdir`, `rename`, `duplicate`,
  `copy`, `move`, `trash`, and `set_tags` (macOS Finder color tags).
- Wire inline rename (`Enter`), context menus, Copy/Paste (`Cmd+C`/`Cmd+V`),
  drag-and-drop (`carry`/`drop`) across folders, sidebar favorites, and
  breadcrumbs, plus external OS file drops.
- Add tabs (`Cmd+T`), Go to Folder dialog (`Cmd+Shift+G`), and background
  recursive search (`Cmd+F`).

### Phase 4 — Performance and Verification
- Stress-test large directories (10k+ entries, e.g. `node_modules` /
  `/usr/bin`) against the 8.33 ms (120 Hz) frame budget using
  `RUST_LOG=moonframe::perf=debug` and `MOONFRAME_FRAME_LOG`.
- Verify zero redraws while idle.
- Add unit tests for `crates/moonframe-fs` (sorting, watching, path
  canonicalization, Trash/write guards).
- Capture light and dark screenshots with `just screenshot` and run `just ci`
  (`check-file-size`, `check-sorted`, tests).

## Open Decisions

1. **Search backend on macOS:** Use `mdfind` (Spotlight index, instant across
   the whole Mac) for global search and a background directory walk for
   current-folder search, or walkdir-only for cross-platform parity?
2. **Trash crate:** Use the `trash` crate (cross-platform, uses
   `NSFileManager.trashItemAtURL` on macOS) vs. a small macOS-only wrapper.
