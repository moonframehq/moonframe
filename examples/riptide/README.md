# Riptide

Enable the Web UI in qBittorrent. From a Moonframe checkout, link the example
with `moonframe app link examples/riptide --yes` and launch it with
`moonframe --profile riptide`.

Open **File → Settings**, then **Connection to the server**, to connect for
this session. Use HTTPS for remote servers. For launch defaults see
[provider.toml](providers/torrent/provider.toml). Set the password in
`RIPTIDE_QBITTORRENT_PASSWORD`. Riptide keeps the session password out of
saved mod state.

## Settings

**File → Settings** opens a window of its own with the engine's settings,
one page per group: Connection, Speed, BitTorrent, Downloads, IP filter,
Proxy (which links to VPN & Privacy) and the connection to the server.
Search covers every page. **Changed by you** lists each setting that
differs from its default, with **Reset**. A change is saved as it is made
(a text field on Return or as it loses focus), and **Undo** takes back the
last one. Both engines answer the same settings; a page shows only what the
engine reports, so the built-in engine leaves out what libtorrent cannot do
from there, such as peer exchange and an incomplete folder. While
the VPN guard is on, the listening port it forwards, UPnP and local
discovery are locked and say why. Anonymous mode stays off: private
trackers ban it. Folders refer to the computer running the engine. Speed
limits use KiB/s, with zero for unlimited.

## Servers

Open **View → Servers** to save a name, Web UI address and username. **Save**
records the profile. **Connect** signs in for this session. After a restart,
select **Sign in** and enter the password again. **Switch** returns to an
open session, including the native engine in a torrent-native build.

Each server has its own VPN guard, selection, completion rules and jobs.
Check the VPN settings on each new endpoint before downloading. Switching
keeps connected engines, their automation and the native API running.
**Forget** disconnects a background server and removes its saved profile.
It leaves the server's torrents, VPN settings and rules intact.

## RSS and completion rules

**View → RSS** uses the current engine. Native mode reads UTF-8 RSS 2.0
and Atom feeds every 15 minutes while Riptide runs. Add a feed URL, turn
on fetching and select feeds in a rule. Words match in any order, ignoring
case. Separate alternatives with `|`. Exclusions reject any listed word.
Regex rules require qBittorrent.

Enabling a rule can download existing unread items. Use **Mark all as read**
before enabling it to skip those. Native mode shows up to 50 entries per
feed and remembers the last 512 automatic attempts per feed across launches.
Failed attempts require manual retry. Automatic downloads accept magnets
and same-origin HTTP(S) links without redirects. Use direct feed URLs.
Native RSS waits during VPN holds, when a bound interface is off the default
route, or when SOCKS is configured. The private native `rss.json` contains
feed addresses and download links in plaintext. Keep it out of shared folders.

**View → Automation** applies the first enabled rule matching the title,
category and tag of an observed download when it completes. Existing seeds
are skipped. A rule can request a move, add a tag, show an in-app notice,
or stop seeding once eligible under **Trackers**. Public torrents can stop
immediately. Unknown privacy or tracker errors prevent automatic stops.
The pending seeding list persists. Disabling or removing a rule cancels
its pending stops. Riptide must be running and connected to observe completion.

## Search and the log

**View → Search** asks Torznab indexers (Prowlarr, Jackett). Add one with
its Torznab address (Prowlarr: `http://localhost:9696/<id>/api`; Jackett:
`…/api/v2.0/indexers/all/results/torznab/api`) and API key. The key is
kept in `riptide-search.json` beside the VPN settings, readable by you
alone, and never shown. Each search opens a tab; filter it by name, seeds
and size. **Add** fetches the .torrent (or takes the magnet) and opens the
Add dialog with it, so cross-seed matching and the VPN guard apply.
While the guard is on, an indexer away from this computer and its network
is asked only while the default route is the VPN interface, and not at
all through SOCKS. qBittorrent's Python search plugins are not supported.

**View → Log** shows the engine's main log or its peers log, newest first,
with levels to show and a find bar. With the native engine it is what
libtorrent reported. Tracker addresses in it are masked.

## Schedule and desktop

The Automation page also holds what runs by itself. **Alternative speeds on
a schedule** and **Run a program** are the engine's own settings
(qBittorrent's `scheduler_*` and `autorun_*`): qBittorrent runs them itself,
the native engine in Riptide. The native engine runs the program without a
shell, each `%N`, `%F` and the like one argument, so a torrent's name is
never read as a command. A command line is confirmed in a dialog the first
time, and again whenever its arguments change; the Web API for the *arr apps cannot set one.

**Quiet** in the status bar caps upload (both limits, never raising a lower
one) for the time chosen, then puts the limits back. **Watch folders** add
each `.torrent` put in them with the folder's save path, category and start
choice, then rename it `.added` (or `.invalid` when it is no torrent); one the
server refuses for now stays and is tried again a minute later. They add to
the selected server, and the VPN guard holds what they add like any other
add. Riptide must be running to watch them. Quiet mode is each server's own.

Notifications post when a download completes, the VPN guard holds or
releases torrents, a tracker starts failing or a rule stops a torrent; each
kind can be turned off, and a click opens the torrent. The Dock icon shows
the overall download progress and how many are downloading, and **Keep
awake** stops the computer sleeping while torrents download (or seed).

## Sonarr and Radarr

In native mode set `RIPTIDE_API_PORT` and a unique `RIPTIDE_API_PASSWORD`
of at least 16 characters before launching. In each application's download
clients, choose **qBittorrent** with host `127.0.0.1`, the chosen port, SSL
off, username `admin` and that password. Give each a distinct category,
leave priority at normal and use **Test**. The API is loopback-only. It
rejects settings changes, save-path overrides and RSS access.

To run both applications' download-client checks against a temporary native
engine, point `SONARR_BIN` and `RADARR_BIN` at their absolute executable
paths. With a working libtorrent build and Python 3, run

```sh
cargo test --locked -p moonframe-torrent --features native validate_arr_clients -- --ignored --nocapture
```

The check uses temporary configuration directories and ephemeral ports.
It verifies authentication and category creation without downloading media.
Indexer searches, imports, queue priorities and per-torrent share limits are
outside this check.

## Managing files

- Check rows to act on a group. The header checks the filtered list. Changing
  the filter or search clears the checks. Right-click a name to manage just
  that torrent.
- To choose files before downloading, select one local `.torrent`, click
  **Look inside and find cross-seeds**, then **Add stopped and choose files**.
  Open the bottom pane if hidden. Uncheck files in **Files**, then start the
  torrent. Magnets need metadata before their file list is available.
- **Manage selection** opens the download folder for a local engine, moves
  storage and exports a single torrent. Exports are named by info hash and
  can contain private tracker credentials. Existing exports are never replaced.
- Removing a torrent keeps its files by default. Riptide checks for shared
  content within the connected engine before deleting files, moving storage
  or renaming a file. It cannot see other clients using the same files.

## Options and the queue

- The **Options** tab under the list sets the selected torrent's speed
  limits, share limits (each global, none or its own) and what happens on
  reaching them (stop or super seeding: Riptide never removes a torrent on
  its own), download order (in order, first and last pieces first), super
  seeding and force start. With rows checked it applies to all of them.
- A share limit that stops torrents is refused, with the reason, while it
  could stop one before its trackers' rule (below) is met; on the native
  engine a limit reached on a protected torrent waits, and **Removal
  review** shows it held. Each limit fires once, and a restart does not
  fire it again.
- **Settings → Queue and share limits** turns queueing on and sets how many
  torrents download, seed and run at once, and the global share limits.
  Unfinished torrents then get a place in the `#` column; **Queued** filters
  the ones waiting. Move them with the toolbar's queue button or **Move in
  queue…** on a row's right-click menu.
- The Add dialog can ask for the first and last pieces first.

## Tracker rules and seeding

Open **View → Trackers** (⌘2) and click a tracker to set a minimum ratio,
seed hours or both. Zero disables one target. The default for private
torrents is a ratio of 1 or 72 hours. The optional freeleech setting
requires only seed time for torrents tagged `freeleech`, ignoring case.
Rules apply to the grouped tracker host and persist in `riptide-rules.json`
beside the profile's VPN settings. No announce URL is saved.

**Needs seeding** lists outstanding requirements. Time left counts seeding
hours, so time spent stopped does not count. A torrent must satisfy all
its trackers. The clock in the torrent list and the removal dialog use the
same rules. **Removal review** lists complete torrents with known privacy
and no outstanding rules or tracker issues. Click a row to inspect it.
These are estimates based on the engine's counters. Check tracker credit
and hit-and-run status on the tracker itself. Riptide never stops a torrent
just because it met a target.

## Storage and cross-seeds

Open **View → Library** (⌘4) and choose **Scan library**. Each scan is a
read-only snapshot. Scan again after changing files or seeding rules.

- **Cross-seeds** groups complete file sets by size, even across renames.
  Shared files are identified separately. Enable SHA-256 comparison before
  scanning to verify separate copies. It reads the full contents of candidate
  files. To add another seed, choose **Add .torrent…** and inspect its match.
  The engine still checks torrent pieces before starting a cross-seed.
- **Shared files** lists each owning torrent. On Unix, disk usage counts
  allocated blocks once per device and inode, including hard links.
  **Reclaimable** excludes shared, hard-linked, incomplete and ineligible
  torrents. Snapshots, clones and other clients may affect actual savings.
- **File issues** flags missing completed files, size changes and unavailable
  metadata. Optional **Untracked** review checks files beside existing
  downloads, skipping hidden files, symlinks and common temporary files.
  It does not descend into unrelated folders. Other applications may still
  need these files. No cleanup runs automatically.
- Native and loopback engines use local paths. Only scan a loopback server
  if it uses this computer's filesystem. Remote scans use engine file lists,
  declared sizes and matching paths. They cannot verify bytes or disk usage.

## Native engine and imports

Build with `torrent-native` and libtorrent-rasterbar 2.x, then set
`RIPTIDE_ENGINE=native`. Confirm your tracker permits Riptide before starting
transfers. The VPN guard is opt-in under **View → VPN & Privacy**. A remote
client that becomes unreachable cannot be stopped by Riptide.

**File → Import from qBittorrent** previews the local server configured at
launch. Choose **Copy only** to leave originals running, or **Copy and stop
each original** to request a stop after the corresponding copy succeeds.
Copies stay stopped for review. Only completed downloads with matching
local paths, file layouts and sizes qualify. Riptide preserves tags, categories
and file priorities. It leaves partial downloads and unsupported layouts in
qBittorrent. Cancel stops future imports. Review any issues and preview again
to retry. Existing torrent hashes are skipped.

Before starting a copy, confirm the original is stopped. To undo a copy,
remove it without deleting files and restart the original if needed.

## Large libraries

Riptide keeps rows and checked hashes in the provider. The table asks for
the visible range as it scrolls. Select-all targets the current filter and
search. If the selected set changes, reopen the action on the new selection.

Run the benchmarks with a release build from the repository root.

```sh
cargo test --locked --release -p moonframe-torrent bench -- --ignored --nocapture --test-threads=1
```

The provider benchmark applies a delta to one tenth of a generated library
and prepares the next publication. It covers 100 to 10,000 torrents.
The workspace benchmark loads the Riptide Luau mods with 10,000 torrents
and measures scrolling, searching, sorting and selection in a 24-row
viewport. Timings exclude network requests, engine polling and GPU paint.
