-- The composer of a chat in a small window: one line with the field between
-- Add files and Send (Stop while the agent works and nothing is typed), and
-- under it one quiet line: what the chat runs with, then what it used.
--
-- Its buttons send `attach`, `stop` and `send-draft` to the module that
-- draws it.

type Props = {
	field: any,
	settings: { any }?,
	tools: any,
	note: any,
	voice: any,
	starting: boolean?,
	typed: boolean?,
	working: boolean?,
	accepts: boolean?,
	usage: any,
	indicator: any,
}

-- The tokens in the context and the cost; how full it is, in the tooltip.
-- Nothing until the agent says.
local function used(usage: any): any
	if usage == nil then
		return nil
	end
	return ui.row {
		gap = "small",
		shrink = false,
		align = "center",
		tooltip = `{usage.text} tokens, {usage.percent}% of the context window`,
		ui.text { string.match(usage.text, "^%S+") or usage.text, class = "chat-box-quiet" },
		usage.cost and ui.text { usage.cost, class = "chat-box-quiet" },
	}
end

return component {
	title = "Chat Box",
	category = "Data",
	icon = "send",
	description = "An agent chat's composer in two slim lines: the field with Add files and Send or Stop, and under it the settings it runs with, the context used and the cost.",
	when = "`agent-chat { compact = true }` draws it; use it for a chat of your own in a small window. For a box with the agent's name and larger controls use `composer`.",
	props = {
		["field"] = "the `ui.input` to write in",
		["settings"] = "elements at the start of the lower line, such as `chat-controls { compact = true }`",
		["tools"] = "a component's element after those, given `starting`",
		["note"] = "an element after those, said once about one of them",
		["voice"] = "an element beside Send, such as a mic",
		["starting"] = "the chat is asked for and not there yet: what it starts with is settled",
		["typed"] = "something is typed: Send is lit",
		["working"] = "the agent works: the button stops it while nothing is typed",
		["accepts"] = "false while nothing can be sent",
		["indicator"] = "an interactive context meter in place of the usage text",
		["usage"] = "a chat view's `usage`: { text = \"14.1k / 200k\", percent, cost? }",
	},
	styles = {
		[".chat-box"] = { background = "card", border = true, border_color = "border", radius = 12, padding = { 6, 8 }, gap = 6 },
		[".chat-box-line"] = { padding = { 0, 4 }, gap = 2 },
		[".chat-box-quiet"] = { color = "muted-foreground", size = "small" },
		[".chat-box-send"] = { background = "foreground", color = "background", radius = 13 },
		[".chat-box-send:idle"] = { background = "#00000000", color = "muted-foreground" },
	},
	example = {
		typed = true,
		usage = { text = "14.1k / 200k", percent = 7, cost = "$0.10" },
	},

	build = function(props: Props)
		local typed = props.typed == true
		local accepts = props.accepts ~= false
		local stopping = props.working == true and not typed
		local line: { any } = {}
		for _, setting in props.settings or {} do
			if setting then
				table.insert(line, setting)
			end
		end
		if props.tools then
			local tools = table.clone(props.tools)
			tools.props = table.clone(tools.props or {})
			tools.props.starting = props.starting == true
			table.insert(line, tools)
		end
		if props.note then
			table.insert(line, props.note)
		end
		table.insert(line, ui.spacer())
		local usage = props.indicator or used(props.usage)
		if usage then
			table.insert(line, usage)
		end
		return ui.column {
			grow = true,
			gap = "small",
			ui.row {
				class = "chat-box",
				align = "center",
				ui.button { icon = "plus", small = true, variant = "ghost", msg = "attach", tooltip = "Add files", disabled = not accepts },
				props.field or ui.input { id = "chat-box", placeholder = "Ask anything", grow = true },
				props.voice or false,
				ui.row {
					class = "chat-box-send",
					state = if typed or stopping then nil else "idle",
					width = 26,
					height = 26,
					shrink = false,
					align = "center",
					justify = "center",
					msg = if stopping then "stop" elseif accepts then "send-draft" else nil,
					tooltip = if stopping then "Stop (Esc)" elseif props.working then "Queue it behind this turn (Enter)" else "Send (Enter)",
					ui.icon { name = if stopping then "square" else "arrow-up", size = "small" },
				},
			},
			ui.row {
				class = "chat-box-line",
				align = "center",
				wrap = true,
				table.unpack(line),
			},
		}
	end,
}
