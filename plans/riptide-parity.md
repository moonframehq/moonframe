# Riptide: what a full client still lacks

Status (2026-12-21): every phase is in a draft PR: 0.1 #549; 1 #559,
2 #557, 3 #552, 4 #553, 5 #551, 6 #558, 7 #556, 8 #555, 9 #554 (1, 6,
7, 8 and 9 stacked on #549). Tests run in the Sheprd VMs cabinet-cast and
v2-cast, never on the host.

Riptide (`examples/riptide`, `crates/moonframe-torrent`,
`crates/moonframe-libtorrent`) covers the private-tracker seeder well: the
VPN guard, tracker rules, hit-and-run checks, cross-seeds, the library scan,
RSS, the Web API for the *arr apps, several servers. Compared with
BoltTorrent 2.4.1 (`~/code/BoltTorrent`), a qBittorrent-parity client, it
lacks most of what a client does every day: statistics, queueing,
per-torrent options, a real settings window, a full details pane,
search and the smaller conveniences. This plan adds them in nine phases,
the ones a qBittorrent user misses first coming first.

Riptide stays a seeder's client on a VPN. Nothing here may route traffic
around the guard, and nothing that changes torrents may be sent from
`update`; it goes from the control clicked, by a mod named in `writers`.

---

## 0. How every feature is built

Each feature goes through the same four layers. A feature is done only
when it works on both engines.

1. **qBittorrent route.** The Web API call in `qbit.rs` (or a new module
   beside it), tested against qBittorrent 5.3 as phases 1-3 were.
2. **Native route.** `native.rs` answers the same `/api/v2/...` path in
   process, so the provider never branches on the engine. What libtorrent
   must do goes into `moonframe-libtorrent` (`bridge.rs`, `shim.cpp`,
   `engine.rs`, with `stub.rs` kept in step for builds without
   `torrent-native`). `webapi.rs` then serves it to the *arr apps when it
   is something they use.
3. **Provider.** The action or the published data, in a module of its own
   (`queue.rs`, `stats.rs`, `fixes.rs`, ...). `lib.rs` gets the `mod` line,
   the doc comment for what `app.torrent` publishes, and one dispatch arm.
4. **Mod.** UI in `examples/riptide`, built from the components in
   `app/components` (`line-chart`, `series-chart`, `heat-grid`,
   `bar-chart`, `stat-tile`, `command-palette`, `settings-page`,
   `settings-nav`, `context-menu`, `filter-builder`, ...) rather than new
   ones. A new mod that writes is added to `writers` in
   `providers/torrent/provider.toml`.

File limits. `lib.rs` is at 943 lines, `native.rs` at 824, `webapi.rs` at
818. New code goes in new modules. `native.rs` should be split before
phase 1 (see 0.1) because every phase adds routes to it.

Performance. The provider already publishes only the visible rows and the
open tab's list, and rebuilds changed rows only. Every addition keeps that:
data for a page that is not shown is not fetched or published, and history
is sampled off the UI thread from the poll the provider already runs. Each
phase that touches the row list, the poll or publication runs the existing
benchmark (`cargo test --locked --release -p moonframe-torrent bench --
--ignored --nocapture --test-threads=1`) before and after, and adds a case
when it adds a hot path (stats sampling, grouping, condition search).

### 0.1 Groundwork (one PR)

- Split `native.rs`: routing (`get_json` and `post_form` by path) in
  `native/routes.rs`, reading and writing preferences in
  `native/preferences.rs`. Nothing changes in behaviour.
- A table of routes in one place (`macro_rules!` or a slice of `(path,
  handler)`), so each phase adds a line in its own module instead of
  growing one `match` that every branch edits.

---

## Phase 1. Per-torrent options and queueing

What qBittorrent users notice first: there is no queue, and limits are
only global (`riptide-manage.luau` sets `dl_limit`, `up_limit` and the
alternative ones in preferences).

**Per torrent**
- Upload and download limits: `torrents/setUploadLimit`,
  `torrents/setDownloadLimit`.
- Share limits by ratio, seeding time and inactive seeding time, each
  "global", "none" or its own value, and the action on reaching them
  (stop, remove, remove with files, super seeding):
  `torrents/setShareLimits` plus the preferences for the global ones.
  The tracker rules in `policies.rs` stay in charge of hit-and-run: a
  share-limit action that would stop or remove a torrent still under a
  tracker's minimum is refused, with the reason, and the Removal review
  shows it.
- Sequential download and first and last pieces first, both toggles on
  an existing torrent: `torrents/toggleSequentialDownload`,
  `torrents/toggleFirstLastPiecePrio`. The Add dialog gets the second
  checkbox beside the first.
- Super seeding (BEP 16): `torrents/setSuperSeeding`.
- Force start past the queue: `torrents/setForceStart`.
- Rename the torrent itself (not just its files): `torrents/rename`.
- Rename folders: `torrents/renameFolder` (files already rename).

**Queue**
- Queueing on or off, maximum active downloads, uploads and torrents,
  slow torrents left out, from preferences (`queueing_enabled`,
  `max_active_downloads`, `max_active_uploads`, `max_active_torrents`,
  `dont_count_slow_torrents` and its thresholds).
- Move up, down, top, bottom: `torrents/increasePrio`, `decreasePrio`,
  `topPrio`, `bottomPrio`.
- A `#` column (queue position) in the torrent table, and "Queued" as a
  status filter.

**Native engine.** The bridge gains: per-torrent `set_upload_limit`,
`set_download_limit`, `set_flags` for sequential, first-last (via piece
priorities), super seeding and auto-managed (force start), `queue_position`
get and set, and session settings for the active limits. Share limits are
enforced by the provider for the native engine (libtorrent has none per
torrent), on the poll it already runs, and the state persists in the native
store beside fast-resume so a restart neither forgets nor repeats one.

**UI.** A **Options** tab in the details pane (limits, share limits,
download order, super seeding, force start), working on the checked rows
when several are checked. Queue moves in the toolbar's selection menu and
the right-click menu, with keys (phase 5).

**Done when** each option round-trips on both engines, the share-limit
action fires once at the threshold and never on a torrent its tracker rule
protects, and the queue holds its limits across a restart of each engine.

---

## Phase 2. Statistics and speed history

Riptide shows the current speeds and nothing over time. BoltTorrent's
statistics are its most visible feature, and for a seeder the number that
matters is upload per tracker over time.

**Recording.** A `stats.rs` module samples on the provider's existing poll:
global down and up totals, and per torrent the uploaded and downloaded
deltas, attributed to its category and its tracker host (grouped as the
filters group them). Samples go into SQLite (`rusqlite`, already in the
workspace) in the profile's folder, one database per server, in buckets
that shrink as they age: 10 s for the last hour, a minute for a day, an
hour for 90 days, a day for ever. A write happens at most once a minute,
off the UI thread. Counters that go backwards (engine restart, a torrent
removed and re-added) count as zero, never negative. Records survive a
torrent's removal.

Gaps are kept, not filled: time the engine was unreachable, or the VPN
guard held torrents, is stored as such and drawn as a marked gap.

**Page.** **View → Statistics** (⌘7), a mod of its own:
- the speed graph, up and down, over 30 minutes, a day, a week, a month,
  with a period picker (`line-chart`/`series-chart`);
- totals for the period beside the period before, the ratio over time;
- top torrents, trackers and categories by upload in the period;
- the hours of the week (`heat-grid`) and a year grid
  (`contribution-graph`);
- dragging across the graph shows what moved in that span and which
  torrents moved it;
- export as CSV (a click, to a file the user picks with `app:pick`).

The statistics publish only while the page shows, and only the chosen
period; the recorder runs either way.

**Per torrent.** A **Speed** tab in the details pane: the same graph for
the selected torrent, from the same database.

**Done when** a day of recording at 10,000 torrents stays within the
poll's budget (benchmark added), the database stays bounded, and the
totals match the engine's own counters over a period without restarts.

---

## Phase 3. What to fix

Riptide finds problems in several places: tracker errors in the filters,
file issues in the library scan, VPN holds in the status bar, stalled
torrents in the list. BoltTorrent shows them in one list, each with a
button that fixes it.

A `fixes.rs` module collects, from what the provider already knows:
- tracker errors and warnings (button: reannounce; or open the tracker
  row);
- torrents stalled for a long time with no seeds (button: reannounce,
  or show the torrent);
- missing files and size changes from the last library scan (button:
  recheck, or relocate with the existing move);
- metadata never arriving for a magnet (button: show);
- the VPN guard holding (button: open VPN & Privacy);
- an engine that does not answer (button: reconnect);
- a full or nearly full disk (button: open the download folder);
- a share limit refused because a tracker rule protects the torrent
  (phase 1; button: open Trackers);
- RSS feeds failing (button: open RSS).

Each issue has a stable id. **Hide** keeps it out of the list until it
changes; hidden ids persist per server. A count shows in the status bar
and on a **Fix** item in the activity bar. The list publishes only while
shown; the count is cheap and always published.

---

## Phase 4. Search conditions and list handling

**Conditions in the search box**, parsed and matched in the provider (the
filter already runs there over the whole list):
`size:>1gb`, `ratio:<1`, `added:<7d`, `seeding:>72h`, `tag:linux`,
`cat:tv`, `tracker:host`, `private:yes`, `state:stalled`, a quoted
phrase, `-word` to exclude, and an info hash. Unknown keys are words, so
nothing a user types fails. A `?` beside the field lists them. Benchmark:
condition search over 10,000 rows within the frame budget.

**The list**
- Group rows by status, category, tracker, folder or day added, with group
  headers and counts (`group-header`), collapsed groups remembered. The
  provider sends groups with the visible range, so the table stays
  virtual.
- A second sort column (shift-click a header).
- Columns the user chooses and orders, among the existing ones and the
  new: added, completed, seeding time, category, tags, save path, queue
  position, availability, ratio limit, uploaded, downloaded. Saved per
  server.
- Invert selection; select all in a group.
- A right-click menu on a row (`context-menu`) with every action that
  applies, including **Copy** (name, info hash v1 and v2, magnet link,
  comment, content path) and **Open destination folder** (a local engine
  only, as Manage does).
- Drag torrents onto a category or tag in the filters to set it.
- A summary of several checked torrents in the details pane (sizes,
  speeds, ratio, states), in place of an empty pane.
- Start, stop or remove everything in a filter, from the filter's
  right-click menu (behind the same remove dialog and its hit-and-run
  warning).

---

## Phase 5. Keyboard and command palette

- A command palette (⌘K, `command-palette`, as Cairn and Pilot use) with
  every action in the menus, the pages, the filters, and a torrent by
  name. Actions that change torrents go from the palette's own click, as
  the toolbar's do, so the palette mod joins `writers`.
- A key for every action in the menus: start, stop, force start,
  reannounce, recheck, queue moves, copy magnet, open the details tabs,
  select all, invert, focus search.
- **Help → Keyboard shortcuts** lists them (`shortcuts`).
- **Pause everything** and **Resume what ran**: stopping the session
  remembers which torrents were running and resumes exactly those. It is
  also what the VPN guard does when it holds, so it reuses that code.

---

## Phase 6. A full details pane

Beside General, Trackers, Peers and Files (and phase 1's Options, phase
2's Speed):

- **Peers**: qBittorrent's flags with a legend, client, connection (TCP or
  uTP), encryption, progress, relevance, our upload to them and theirs to
  us. Right-click to copy an address or **Ban** (`transfer/banPeers`).
  **Add peers** by address (`torrents/addPeers`; refused for private
  torrents, where it would break the tracker's rules). Country is left out
  (it needs a GeoIP database Riptide does not ship).
- **Pieces**: the pieces bar (have, downloading, missing) and the
  availability bar, from `torrents/pieceStates` and
  `torrents/properties`. Drawn as one element with a run-length encoded
  value, not a node per piece.
- **HTTP sources**: web seeds, list, add, edit, remove
  (`torrents/webseeds`, `addWebSeeds`, `editWebSeed`, `removeWebSeeds`).
  Hidden for private torrents.
- **Journal**: what happened to this torrent (added, started, completed,
  stopped by a rule, moved, tracker errors, held by the guard), kept by
  the provider in the phase 2 database.
- **General** adds: added and completed dates, seeding time, time active,
  pieces and piece size, save path, created by, comment, wasted, connections
  out of the maximum, both info hashes.

Every tab is fetched only while open, as today.

**Native engine.** Peer flags and client names, piece states and
availability, web seeds, ban (an IP filter rule) and connect-peer in the
bridge.

---

## Phase 7. Settings window

**File → Settings** today only connects to a server. It becomes a
settings window (`settings-page`, `settings-nav`), one page per group,
searchable, with a line saying what each group is for and **Changed by
you** listing every setting that differs from the default, each with a
way back. Saved at once, with undo for the last change. Values come from
`app/preferences` and go back through `app/setPreferences`, both engines.

Pages:
- **Connection**: listen port (locked to the VPN's while the guard
  forwards one), connection limits, uTP and TCP, rate limits for uTP,
  LAN peers and overhead.
- **Speed**: global and alternative limits (moved from Manage), the
  schedule for alternative limits (phase 8).
- **BitTorrent**: DHT, PeX, LSD (forced off while the guard binds, shown
  as such), encryption (prefer, require, allow, off), anonymous mode
  (always off with an explanation: private trackers ban it), queueing
  (phase 1), share limits (phase 1).
- **Downloads**: default save path, incomplete folder, move on
  completion, content layout, add stopped, pre-allocation, `.!qB`
  extension, excluded file names, categories with their own folders and
  automatic management.
- **IP filter**: a blocklist by file or URL (P2P/eMule format), banned
  peers list with removal.
- **Proxy**: kept under VPN & Privacy, as the guard's SOCKS5 route already
  is; this page links there.
- **Connection to the server**: what File → Settings does today.

Changing a network setting while the guard holds goes through the guard,
which already owns the interface and port, and never loosens it.

---

## Phase 8. Automation and the desktop

- **Alternative speeds on a schedule**: from and to times and days, from
  preferences (`scheduler_enabled`, `schedule_from_*`, `schedule_to_*`,
  `scheduler_days`). The native engine runs the schedule in the provider.
- **Quiet mode**: one switch in the status bar that caps upload to a set
  value so calls and games keep the network; a temporary override of the
  limits, restored when switched off or after a chosen time.
- **Watch folders**: each with its own save path, category and whether
  torrents start; a `.torrent` added is renamed, not deleted. qBittorrent
  does this itself (`scan_dirs`); the native engine watches in the
  provider, and what it adds obeys the guard like any other add.
- **Run a program** when a torrent is added or completes, with
  qBittorrent's parameters (`%N %L %G %F %R %D %C %Z %T %I %J %K`).
  qBittorrent runs it itself (`autorun_*`); the native engine runs it from
  the provider without a shell, arguments split once and each parameter
  substituted as one argument, so a torrent name cannot inject a command.
  Setting it is a writers-only action, and the program path is confirmed
  in a dialog the first time.
- **Notifications** (`app:notify`): a download completes, the guard holds
  or releases, a tracker starts failing, a rule stops a torrent. Each kind
  can be turned off. A click opens the torrent.
- **Progress on the Dock icon**: the overall download progress and a badge
  for active downloads, through Moonframe's `app:dock`.
- **Keep the computer awake** while downloading or seeding, a setting,
  through `app:awake` (what the `caffeine` component uses).
- **Sleep or shut down when downloads finish**: left out (see the end).

---

## Phase 9. Search and the engine log

**Torznab search** (Prowlarr, Jackett). A `search.rs` module queries the
indexers the user adds (URL and API key, the key kept out of saved mod
state, as the session password is). Results in one table with tabs and
history; filters by name, seeds and size; **Add** opens the Add dialog
with the link, so cross-seed matching and the guard apply. Requests go
through the guard's route when it is on, so an indexer never sees the home
address. qBittorrent's Python search plugins are left out: running
third-party Python is not a risk a seeder's client should take.

**Engine log.** **View → Log**: the main log and the peers log
(`log/main`, `log/peers`, both engines; the native engine logs its alerts
into the same ring), a level filter and search (`find-bar`). Tracker URLs
are masked as everywhere else.

---

## Left out

From BoltTorrent, on purpose:
- **Awards, the two looks, the mini window**: no use to a seeder, and the
  look is Moonframe's own (themes, `style.luau`).
- **E-mail on completion, lock the window, sleep or shut down when done**:
  small use, real risk (stored mail credentials, a shutdown from an
  automation).
- **I2P, DLNA, the embedded tracker, Windows integration**.
- **Search plugins in Python** (phase 9).
- **Air**, BoltTorrent's split between downloads on the home connection
  and seeding through the VPN. Riptide guards everything by design. A
  guard that covers some categories only is a possible later option, not
  part of this plan.

## Order and size

| Phase | What | Rough size |
| --- | --- | --- |
| 0.1 | Split `native.rs`, a route table | small |
| 1 | Per-torrent options, queueing | large (bridge work) |
| 2 | Statistics and speed history | large |
| 3 | What to fix | medium |
| 4 | Search conditions, list handling | medium |
| 5 | Command palette, keys, pause and resume | small |
| 6 | Details pane | medium (bridge work) |
| 7 | Settings window | large |
| 8 | Automation and the desktop | medium |
| 9 | Torznab search, engine log | medium |

Phases 3, 4 and 5 touch no engine code and can run in parallel with 1
and 2. Each phase is one or more PRs of its own; each that changes
something visible includes screenshots, light and dark.

## Decided (2026-12-21)

1. Statistics: one SQLite file per server.
2. Share-limit actions stop or switch to super seeding; none removes a
   torrent.
3. Torznab search is in scope (phase 9).
4. Dock progress: Moonframe already has `app:dock`, so phase 8 needed no
   host change.
