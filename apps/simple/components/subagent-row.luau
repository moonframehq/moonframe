-- One sub-agent on a line: how it stands, its name and how long it took. With
-- `detail`, what it does now or found under its name.

type Props = { agent: any, detail: boolean?, selected: boolean?, msg: any, to: string? }

local LOOKS: { [string]: { icon: string, class: string, says: string } } = {
	running = { icon = "loader-circle", class = "subagent-running", says = "Running" },
	done = { icon = "check", class = "subagent-done", says = "Done" },
	failed = { icon = "circle-x", class = "subagent-failed", says = "Failed" },
	stopped = { icon = "circle-stop", class = "subagent-muted", says = "Stopped" },
	unknown = { icon = "bot", class = "subagent-muted", says = "Sent to the background: its agent does not say how it ended" },
}

return component {
	title = "Sub-agent Row",
	category = "Simple",
	icon = "bot",
	description = "One of a chat's sub-agents on a line: how it stands, its name, how long it took, and what it does or found.",
	when = "Simple's lists of a chat's sub-agents.",
	props = {
		["agent"] = "one of a chat view's `subagents`",
		["detail"] = "a second line, with its current step or how its result starts",
		["selected"] = "its details show",
		["msg"] = "sent by a click",
		["to"] = "where that goes, if not the drawing one",
	},
	styles = {
		[".subagent-row"] = { padding = { 5, 8 }, radius = 7, gap = 8 },
		[".subagent-row:hover"] = { background = "list-hover" },
		[".subagent-row:selected"] = { background = "secondary" },
		[".subagent-running"] = { color = "accent" },
		[".subagent-done"] = { color = "success" },
		[".subagent-failed"] = { color = "danger" },
		[".subagent-muted"] = { color = "muted-foreground" },
	},
	example = { agent = { call_id = "a", label = "Compare driving routes", status = "done", detail = "Going north to south saves 18 minutes.", took = "1m 20s" }, detail = true },

	build = function(props: Props)
		local agent = props.agent
		local look = LOOKS[agent.status] or LOOKS.unknown
		return ui.row {
			key = agent.call_id,
			class = "subagent-row",
			selected = props.selected == true,
			shrink = false,
			align = "center",
			tooltip = `{agent.label}\n{look.says}`,
			msg = props.msg,
			to = props.to,
			ui.icon { name = look.icon :: any, size = "small", class = look.class, spin = agent.status == "running" },
			ui.column {
				grow = true,
				width = 0,
				gap = "none",
				ui.text { agent.label, size = "small", truncate = true },
				props.detail and agent.detail and ui.text { agent.detail, size = "small", tone = "muted", truncate = true },
			},
			agent.took and ui.text { agent.took, size = "small", tone = "muted" },
		}
	end,
}
