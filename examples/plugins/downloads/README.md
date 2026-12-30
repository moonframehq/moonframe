# Downloads for Simple

Enable **Downloads** under **Plugins…**, then choose it in the activity bar.
The optional plugin's ID is `downloads` and its link is
`simple://app/downloads`. The host needs the native `torrent` feature.

## Connect

1. Enable the Web UI on the qBittorrent server you control. Downloads
   defaults to `http://127.0.0.1:8080`. To choose another server, set
   `SIMPLE_QBITTORRENT_URL` before starting Simple, for example
   `https://seedbox.example:8443`. Use an origin only. Paths, embedded
   credentials, queries and fragments are rejected. HTTP is limited to
   `127.0.0.1`, `[::1]` and `localhost`.
2. Check the origin shown in Downloads. Enter the Web UI username and
   password, then press **Connect**. Both are required for each session.
   The initial configuration preview is local. No connection is attempted
   until you press **Connect**.
3. Press **Refresh** for a new snapshot. **Disconnect**, leaving the
   activity, hiding its window or covering it with full chat releases this
   window's session. A request already in flight may finish. Disconnecting
   leaves the server and its transfers running.

## Manage existing transfers

- See total and individual rates, progress, ETA, status and free space.
  Choose a status, search by name or use Riptide conditions such as
  `tag:linux size:>1gb`. Click a sort column again to reverse it. Filtering,
  sorting and paging run against the whole cached library in Rust.
- Select one transfer for its save path, sharing limits, tags and swarm.
  **Trackers**, **Peers** and **Files** fetch only the chosen detail.
  Results are paged in groups of 20. Refresh returns to the transfer list.
- **Pause** or **Resume** and confirm. Resuming may download or seed
  immediately. Check your tracker's seeding requirements before pausing.
  To change one transfer's rate, enter a whole number of KiB/s from 0
  through 2,000,000, choose **Limit down** or **Limit up** and confirm.
  Zero removes that limit. An empty field cannot clear it.
- **Server** shows connection information, speed profiles, queue limits
  and sharing settings. **RSS rules** lists names, status, categories and
  feed counts. Server-wide settings and rules are read-only. Use qBittorrent
  to add new downloads, change automation or remove data.

## Access and implementation

The [manifest](providers/torrent/provider.toml) selects the private,
on-demand mode of [Riptide's torrent provider](../../../crates/moonframe-torrent/src/downloads.rs).
Only the shell-mounted `downloads#shown` can request data. Remove that
entry from `writers` for read-only access. A small presence component can
only release the session on unmount. The guarded mod declares no agent API
and saves no state.

Username and masked password fields send edits directly to the native
provider. The address is fixed at provider startup. A form can only match
that address. Redirects and proxies are disabled. Credentials and cookies
stay in memory in the originating session. No account profiles, Riptide
environment credentials, native engine, scheduled polls or automatic rules
are used. Private replies go to the requesting window without publishing
`app.torrent`. Replies omit the login credentials, tracker paths and
messages, RSS feed addresses, raw preferences and remote error bodies.

## Offline tests

The plugin and core tests inject private replies. The native suite uses
an in-memory fake Web API. The ignored release benchmark times a full page
from private reply through Luau rendering.

```sh
MOONFRAME=target/debug/moonframe just test-plugins downloads
cargo test --locked -p moonframe-torrent --lib -- downloads::
cargo test --locked -p moonframe-core --lib -- simple_downloads::
cargo test --release --locked -p moonframe-core --lib -- simple_downloads::transfer_page_cost --ignored --nocapture
```
