-- A command the user ran themselves with `!`, and what it printed: the last
-- lines, all of them on a click.

type Props = {
	key: string?,
	row: any,
	open: boolean?,
}

-- Lines shown while folded.
local LINES = 12

-- The last `LINES` lines of `text`, and how many came before them.
local function last_lines(text: string): (string, number)
	local lines = string.split(text, "\n")
	local before = #lines - LINES
	if before <= 0 then
		return text, 0
	end
	return table.concat(lines, "\n", before + 1), before
end

return component {
	title = "Chat Shell",
	category = "Data",
	icon = "square-terminal",
	description = "A command the user ran in a chat's folder, with what it printed (the last lines, all on a click), and why it failed.",
	when = "A `shell` row of a chat view; `agent-chat` draws it already. For a command an agent ran use `tool-group`; for a live terminal `ui.terminal`.",
	props = {
		["key"] = "the row's key, so it stays in place as others arrive",
		["row"] = "{ type = \"shell\", key, command, output, state = \"running\" | \"done\" | \"failed\", note? }",
		["open"] = "all the output shows; a click on the line that says how much is left out sends `{ fold = row.key }`",
	},
	styles = {
		[".agent-chat-shell"] = { border = true, border_color = "border", radius = 8, padding = { 8, 10 } },
		[".agent-chat-shell-command"] = { font = "mono", weight = "medium" },
		[".agent-chat-shell-output"] = { font = "mono", size = "small" },
		[".agent-chat-shell-note"] = { color = "danger", size = "small" },
		[".agent-chat-shell-more"] = { color = "muted-foreground", size = "small" },
	},
	example = { row = { type = "shell", key = "s1", command = "ls", output = "Cargo.toml\nREADME.md\ncrates\n", state = "done" } },

	build = function(props: Props)
		local row = props.row
		local output = (string.gsub(row.output or "", "%s+$", ""))
		local shown, before = last_lines(output)
		if props.open then
			shown = output
		end
		local running = row.state == "running"
		return ui.column {
			key = props.key,
			class = "agent-chat-shell",
			gap = "small",
			ui.row {
				gap = "small",
				align = "center",
				ui.icon { name = "square-terminal", size = "small" },
				ui.column { grow = true, ui.text { row.command, class = "agent-chat-shell-command", wrap = true } },
				running and ui.text { "Running…", size = "small", tone = "muted" },
				row.note and ui.text { row.note, class = "agent-chat-shell-note" },
				ui.button { icon = "copy", small = true, variant = "ghost", tooltip = "Copy the output", copy = output },
			},
			before > 0 and ui.row {
				msg = { fold = row.key },
				ui.text { if props.open then "Show less" else `Show {before} more lines`, class = "agent-chat-shell-more" },
			},
			if shown ~= ""
				then ui.text { shown, class = "agent-chat-shell-output", wrap = true }
				elseif not running then ui.text { "It printed nothing", class = "agent-chat-shell-more" }
				else nil,
		}
	end,
}
