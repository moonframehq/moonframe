-- A chat's sub-agents over its message box: a pill that counts them, and on a
-- click those running and the last few that ended. All of them, however many a
-- long chat had, are in the panel (components/subagents-panel).

local subagent_row = use "subagent-row"

type Props = { id: string?, chat: string, window: number?, agents: { any }, before: number?, to: string? }
type State = { open: boolean }

-- Ended ones listed, and how high the list grows before it scrolls: a new
-- chat's window is 480 high.
local RECENT = 3
local HEIGHT = 280

-- The last to end first. When one ended may not be known, but it was after it
-- started.
local function last_ended(ended: { any }): { any }
	local order: { { agent: any, at: number, index: number } } = {}
	for index, agent in ended do
		table.insert(order, { agent = agent, at = agent.ended_ms or agent.started_ms or 0, index = index })
	end
	table.sort(order, function(a: any, b: any): boolean
		return if a.at == b.at then a.index > b.index else a.at > b.at
	end)
	local out: { any } = {}
	for index = 1, math.min(#order, RECENT) do
		table.insert(out, order[index].agent)
	end
	return out
end

local function row(agent: any): any
	local item = subagent_row { agent = agent, detail = true, msg = { show = agent.call_id } }
	if agent.status ~= "running" or not agent.stoppable then
		return item
	end
	return ui.row {
		key = agent.call_id, align = "center", gap = "small", shrink = false,
		ui.column { grow = true, width = 0, item },
		ui.button {
			"Stop", variant = "outline", small = true, tooltip = `Stop {agent.label}`,
			msg = { stop = agent.call_id },
		},
	}
end

local function heading(text: string): Element
	return ui.text { text, size = "small", tone = "muted", class = "subagents-heading" }
end

return component {
	title = "Sub-agents Pill",
	category = "Simple",
	icon = "bot",
	description = "How many sub-agents a chat has had, over its message box; a click lists those running and the last few that ended.",
	when = "Simple's chat only: the shell hears `{ subagents = chat, window, pick }` and shows them in the panel.",
	props = {
		["id"] = "one per chat",
		["chat"] = "the chat's id",
		["window"] = "the number of its window, for the shell to open it",
		["agents"] = "its view's `subagents`",
		["before"] = "its view's `subagents_before`",
		["to"] = "who shows them all (default the shell)",
	},
	styles = {
		[".subagents-pill"] = { padding = { 3, 10 }, radius = 999, gap = 6, border = "all", border_color = "border", color = "muted-foreground" },
		[".subagents-pill:hover"] = { background = "list-hover", color = "foreground" },
		[".subagents-pill:selected"] = { background = "secondary", color = "foreground" },
		[".subagents-heading"] = { padding = { 6, 8, 2, 8 } },
		[".subagents-all"] = { padding = { 6, 8 }, radius = 7, gap = 6 },
		[".subagents-all:hover"] = { background = "list-hover" },
	},
	example = {
		id = "example",
		chat = "a",
		agents = {
			{ call_id = "a", label = "Compare driving routes", status = "done", detail = "Going north to south saves 18 minutes.", took = "1m 20s" },
			{ call_id = "b", label = "Find parking near each stop", status = "running", detail = "Searching: street parking", took = "1m 05s" },
		},
	},

	init = function(previous: State?, _props: any, restored: boolean): State
		return if previous and not restored then previous else { open = false }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" then
			state.open = not state.open
			return state, nil
		elseif msg == "close" then
			state.open = false
			return state, nil
		elseif state.open and type(msg) == "table" and msg.stop then
			for _, agent in props.agents do
				if agent.call_id == msg.stop and agent.status == "running" and agent.stoppable then
					return state, { { to = props.to or "provider:chat", msg = { stop_activity = agent.call_id, chat = props.chat } } }
				end
			end
		elseif type(msg) == "table" and msg.show ~= nil then
			state.open = false
			return state, { { to = props.to or "shell", msg = { subagents = props.chat, window = props.window, pick = msg.show } } }
		end
		return nil, nil
	end,

	build = function(props: Props, state: State)
		local agents = props.agents
		local count = #agents + (props.before or 0)
		local running = 0
		for _, agent in agents do
			running += if agent.status == "running" then 1 else 0
		end
		-- Built only while open: the pill draws again each second as one runs.
		local content: any = ui.column {}
		if state.open then
			local now: { any }, over: { any }, ended: { any } = {}, {}, {}
			for _, agent in agents do
				if agent.status == "running" then
					table.insert(now, 1, row(agent))
				else
					table.insert(over, agent)
				end
			end
			for _, agent in last_ended(over) do
				table.insert(ended, row(agent))
			end
			content = ui.column {
				gap = "none",
				ui.column {
					gap = "none",
					scroll = true,
					max_height = HEIGHT,
					#now > 0 and heading "Running",
					ui.column { gap = "none", shrink = false, table.unpack(now) },
					#ended > 0 and heading "Recently ended",
					ui.column { gap = "none", shrink = false, table.unpack(ended) },
				},
				ui.row {
					class = "subagents-all",
					align = "center",
					msg = { show = false },
					ui.text { if count > #now + #ended then `See all {count}` else "Open in the panel", size = "small" },
					ui.spacer(),
					ui.icon { name = "panel-right", size = "small", tone = "muted" },
				},
			}
		end
		local words = `{count} {if count == 1 then "sub-agent" else "sub-agents"}`
		return ui.row {
			shrink = false,
			ui.popover {
				open = state.open,
				dismiss = "close",
				side = "top",
				align = "start",
				gap = 6,
				width = 360,
				keys = { escape = "close" },
				style = { padding = 6, radius = 12 },
				content = content,
				ui.row {
					class = "subagents-pill",
					selected = state.open,
					align = "center",
					msg = "toggle",
					ui.icon { name = if running > 0 then "loader-circle" else "bot", size = "small", spin = running > 0 },
					ui.text { if running > 0 then `{words} · {running} running` else words, size = "small" },
				},
			},
		}
	end,
}
