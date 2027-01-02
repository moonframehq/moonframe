# Interactive MCP Apps (experimental)

Simple can open a self-contained tool result above the message box in a local window chat. The tool's text stays in the conversation. Choose **Open app** to run the view, **Close** to reset it, or **×** to dismiss its card. Simple keeps the latest app per chat in memory, up to 12 chats. New results start closed.

## Try the counter

1. On macOS, in **Settings → Connections**, add a command such as `python3 "/absolute/path/to/apps/simple/fixtures/mcp-apps/counter.py"`. Use the path in your checkout.
2. Select **Read interactive MCP Apps from this command (experimental)** before adding it. This enables the stdio adapter for a server that declares its UI in `tools/list`. As with any command connection, only run programs you trust.
3. In a new chat, ask the agent to call `show_counter` with `start` set to 7. Open the card and press **+**. The count changes locally, without a second tool call.

For a server that embeds the UI in its tool result, leave the checkbox off. Try the same command with `--embedded` appended. Embedded resources work through the gateway for HTTP connections too.

## Boundaries

- The [tool permission](mcp-permissions.md) and chat checks run before the call. Only the stdio adapter resolves `_meta.ui.resourceUri` or `_meta["ui/resourceUri"]` via `resources/read`, on that same connection. It hides app-only tools from the model and never fetches a URL.
- Simple accepts `ui://` resources with MIME type `text/html;profile=mcp-app` and UTF-8 text or base64 HTML up to 512 KiB. The whole delivery must fit in 896 KiB. Keep scripts and styles inline. HTML in ordinary tool text never runs.
- The temporary WebKit view uses a script-only, opaque-origin sandbox and blocks external loads. After the MCP Apps `2026-01-26` handshake it sends just that call's arguments, text and structured output. It grants no tools, resource reads, chat messages, native bridge, popups, downloads or external links. Server requests for additional capabilities or network access are ignored.
- Rendering requires a macOS build with `web-view` and `mcp-servers`. Other builds retain the text response. Worktree, remote and headless sessions have no interactive view. Restarting Simple clears the views.

## Regression checks

Run `cargo test -p moonframe-mcp-servers apps::` and `cargo test -p moonframe-core --lib simple_tools::mcp_app`. With Node, Playwright and Chromium available, set `MCP_APP_BROWSER_TEST=1` on the first command to click the counter in the actual generated document and check isolation. Set `MCP_APP_EXECUTABLE` to an absolute path to a built Moonframe executable to exercise the stdio adapter through the gateway, and `CHROMIUM` if using a local Chromium binary.
