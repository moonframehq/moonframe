-- A handle to the latest interactive result in this local chat. The
-- document, tool input and output stay in the native provider.
type Props = { window: string, result: { id: string, server: string } }
type State = { open: string?, dismissed: string? }

return component {
	title = "MCP App",
	category = "Simple",
	icon = "panels-top-left",
	description = "Open a tool's interactive result in a temporary sandbox.",
	when = "Above Simple's message box, for a result in app.mcp.apps.",
	props = {
		["window"] = "the local chat window",
		["result"] = "its latest result handle and server name",
	},
	example = { window = "window-1", result = { id = "demo", server = "counter" } },
	styles = {
		[".mcp-app"] = { padding = 8, border = true, border_color = "border", radius = 10 },
	},

	init = function(): State
		return {}
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "open" then
			state.open = props.result.id
			return state, { { to = "app:grow", msg = { width = 680, height = 640 } } }
		elseif msg == "close" then
			state.open = nil
		elseif msg == "dismiss" then
			state.dismissed, state.open = props.result.id, nil
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State, app: any)
		local result = props.result
		if state.dismissed == result.id then return ui.row { height = 0 } end
		local supported = app and app.capabilities and app.capabilities["web-view"] == true
		local open = supported and state.open == result.id
		return ui.column {
			class = "mcp-app", gap = "small", shrink = false,
			ui.row {
				align = "center", gap = "small",
				ui.icon { name = "panels-top-left", size = "small" },
				ui.text { result.server, truncate = true, weight = "medium" },
				ui.text { "MCP App · Experimental", tone = "muted", size = "small" },
				ui.spacer(),
				supported and ui.button { if open then "Close" else "Open app", small = true, variant = "outline", msg = if open then "close" else "open" },
				not open and ui.button { icon = "x", tooltip = "Dismiss interactive result", small = true, variant = "ghost", msg = "dismiss" },
			},
			not supported and ui.text { "Interactive results require Simple’s macOS web view.", size = "small", tone = "muted", wrap = true },
			open and ui.text { "Sandboxed · No tool access · Changes disappear when closed", size = "small", tone = "muted", wrap = true },
			open and ui.row {
				height = 260, shrink = false,
				ui.view { name = "mcp-app", id = "result", props = { window = props.window, result = result.id } },
			},
		}
	end,
}
