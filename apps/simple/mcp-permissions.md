# MCP tool permissions

In **Settings → Connections**, select an MCP server. Under **Tool permissions**, choose a default for this connection, then list its tools. For a command server, **Run command to list tools** starts the configured program. Refresh the list after the server changes.

| Choice | What happens in Simple |
| --- | --- |
| Allow | The gateway forwards the call without asking. The agent may still ask separately. |
| Ask | A native dialog shows the agent, server, tool and argument preview. **Allow Once** approves just that call. Closing, timing out or having no approval service blocks it. |
| Deny | The gateway hides the tool and rejects calls using a remembered name. |
| Default | Removes this tool's override. The connection default also covers newly discovered tools. |

The initial default is **Allow** to preserve existing behavior. Select **Ask** or **Deny** as the default to restrict future tools. Changes apply to subsequent calls in all local chats. A chat's server switch and the server's own access rules still apply.

Rules stay in `tool-permissions.json` beside this app's `mcp.toml`, scoped to the saved connection and destination. Removing and adding a connection creates a new identity. Simple stores no call arguments in that file. The dialog marks previews truncated after 4 KiB.

These controls cover Simple's MCP gateway. They cannot restrict independent agent connections, shell access, or what a local server does when started. Ask needs a running Simple window and the local approval socket (macOS or Linux). Headless calls without it are blocked.
