# MCP servers in Simple

Let Simple's agent use the user's own MCP servers (Linear, Notion, Playwright,
a local command, any Streamable HTTP server with OAuth), managed from Simple
itself.

**Changed on 2026-12-28: Simple and Sheprd are two independent apps that share
crates, not a list.** Simple has its own `mcp.toml`, sign-ins, keys and gateway:

- `sheprd-mcp`'s `Owner` says whose list a `Config` is, so the same code keeps
  Simple's in a folder of its own (`<state>/mcp-<profile>` when Moonframe runs
  it, `<state>/mcp` as an app by itself) with credentials of its own. The
  sign-in page and the client a server registers say Simple.
- On macOS the credentials are in the Keychain only in a signed build, which
  `MOONFRAME_SIGNED_BUILD` tells the crates as they compile (moonframe-providers'
  `signed`). Any other build has a private file beside the list.
- `moonframe-mcp-servers` signs in itself: it opens the browser and waits on a
  thread. The address is never published, as every mod reads `app.mcp`.
- `moonframe mcp servers` is the gateway a chat gets, `moonframe-gateway`, and
  `sheprd-acp --no-gateway` leaves out Sheprd's. The release `sheprd-acp.sh`
  pins has to have that option; a chat whose program lacks it says so.
- A chat's switches filter what the gateway offers. They do not hold an agent
  that has a shell: it runs as the user, so it can run the same gateway for
  another folder. In a signed build the folder is part of the Keychain entry's
  name, so a list written elsewhere finds no sign-in.
- Sheprd's servers are offered under "Set up in other apps", without their
  sign-ins, off or limited as they are there. Some services, X among them, keep one sign-in per app and user:
  signing in here with the same client ID ends the one in Sheprd.

Later, `sheprd-mcp` and `sheprd-credentials` can move to Moonkit
(`moonkit-mcp`, `moonkit-oauth`, `moonkit-credentials` in its PLAN.md); `Owner`
is what makes them no app's own.

What follows is the first version, which shared Sheprd's list.

## What is already there

- **Moonframe's own servers reach every chat.** `crates/moonframe/src/mcp.rs`
  `offer()` lists `moonframe-app`, `-diagrams`, `-edit`, `-location`;
  `moonframe-chat` passes them to `sheprd-acp --headless` as repeated
  `--mcp-server <McpServerStdio JSON>` (`crates/moonframe-chat/src/program.rs`).
- **sheprd-acp already adds the user's servers.** At every launch, switch
  and restore, `sheprd-acp/src/mcp.rs::with_gateway` reads Sheprd's
  `~/.config/sheprd/mcp.toml` and, when a trusted, enabled server allows the
  agent, adds one stdio server `sheprd-gateway` = `sheprd-acp mcp-gateway
  <agent>`. That forwarder joins Sheprd's gateway daemon (`mcp-runtime/
  gateway.sock`) or, without one, serves the gateway in-process. The
  gateway proxies stdio and HTTP upstreams, handles OAuth/bearer/header
  credentials (Keychain via `sheprd-credentials`), filters by agent, tool
  allowlist and folder policy, and names tools `server__tool`.
- So a Simple chat **already gets** whatever the user set up in Sheprd's
  Settings > MCP. What Simple lacks: seeing, adding, signing in to and
  switching servers, and showing their calls well.

## Decisions

1. **One list, shared with Sheprd.** Simple requires Sheprd; its chats run on
   sheprd-acp, which reads Sheprd's `mcp.toml`. A separate Simple list would
   need a second gateway and would not reach the agent anyway. Simple edits
   the same file through `sheprd_mcp::gateway::Config::local().edit()`
   (file-locked, so both apps can edit safely).
2. **Link `sheprd-mcp` with `gateway`, not the `sheprd mcp servers` CLI.** The
   CLI defers adds and all credentials to "Review in Settings > MCP", so it
   cannot carry a self-contained UI. Linking needs the herdr pin bumped:
   today's rev (d68e0cc, 2026-11-27) predates the gateway (2026-12-12).
   Bumping moves every `herdr-*` crate at once (see repo memory
   `bump-sheprd-pin`); do it as its own first PR.
3. **Behind a cargo feature `mcp-servers`**, on for Simple's bundle, off in
   the library (niche host features stay opt-in).
4. **Fleet sharing and phone review stay Sheprd's.** Simple shows a shared
   or pending server read-only with "Manage in Sheprd".

## Built (first pass)

1. **Pin bump** to sheprd main 17e5b90 with `herdr-mcp` (gateway). The chat
   client keeps reading protocol revision 6 (`READS` in
   `moonframe-chat/src/link.rs`), so a newer `sheprd-acp` keeps sending whole
   snapshots and changes; new server messages it never asks for are ignored.
2. **`mcp` native provider** (`crates/moonframe-mcp-servers`, feature
   `mcp-servers`): `app.mcp = { available, sheprd, active, servers, presets,
   imports? }`. It writes `mcp.toml` itself only for what needs no
   credential (add a preset / URL / command / import, enable, disable, remove
   one with no sign-in). Sign-in, sign-out and removing a signed-in server go
   to `sheprd mcp servers <op> NAME`, and each server's sign-in state and
   tool count come from `sheprd mcp servers list --json`: the credentials are
   in the login Keychain under Sheprd's signature, and an app here reading
   them would make macOS ask. No file watch and no timer: a view sends
   `{ look = true }` as it opens.
3. **Simple**: a plug button in the bar (badge = active servers) opens the
   `mcp-servers` popover: list with state, sign in, switch, remove (press
   twice); presets, imports, and a URL-or-command field to add.
4. **Agent**: `show_tools` and `add_mcp_server` (asks the user) in Simple's
   `COMMANDS`; `tells` gives it `mcp.servers` and `mcp.presets`; the brief
   says the tools come as `sheprd-gateway`'s.
5. **Chat view**: `mcp__sheprd-gateway__linear__create_issue` shows as
   "Linear · create issue". `builds` already allows only the window's own
   Luau and `moonframe-app` tools, never the gateway's.

## Open questions / upstream

- **Late servers.** `with_gateway` attaches the gateway only if a server was
  active when the chat started. A server added mid-chat reaches it only if
  one already was (the gateway sends `tools/list_changed`); otherwise the
  chat needs a restart. Upstream fix: a sheprd-acp flag (or env) to always
  attach the gateway, which Simple would pass.
- **Per-app scoping.** `agents` filters by agent, and folder policies match
  exact folders, while each Simple chat has its own `window-N` folder. "Only
  in Simple" needs a prefix folder rule or an `apps` allowlist upstream.
  Until then a server is on for every Sheprd and Simple chat of that agent.
- **No Sheprd daemon running.** Each chat then runs its own in-process
  gateway (works, but no shared upstream sessions). Acceptable for v1.
