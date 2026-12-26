-- Every sub-agent a chat has had, in the panel on the right: under the prompt
-- each was started for, the newest prompt first, so a long chat's many read as
-- what happened when. A click shows what one did under the list
-- (components/subagent-details).

local segmented = use "segmented"
local subagent_details = use "subagent-details"
local subagent_row = use "subagent-row"

type Wanted = { n: number, pick: (string | boolean)? }
type Props = { id: string?, chat: string, wanted: Wanted?, view: any, to: string? }
type State = { picked: string?, heard: number, only: string }

-- Under this many, there is nothing to look for.
local MANY = 8

local function chat_view(props: Props, app: any): any
	if props.view then
		return props.view
	end
	for _, chat in (app and app.chat and app.chat.chats) or {} do
		if chat.id == props.chat then
			return chat.view
		end
	end
	return nil
end

-- The one whose details show: as last asked for from the pill, until the user
-- picks another here.
local function picked(props: Props, state: State): string?
	local wanted = props.wanted
	if wanted and wanted.n ~= state.heard then
		return if type(wanted.pick) == "string" then wanted.pick else nil
	end
	return state.picked
end

local function said(props: Props, state: State, call: string?)
	state.picked = call
	state.heard = if props.wanted then props.wanted.n else state.heard
end

return component {
	title = "Sub-agents Panel",
	category = "Simple",
	icon = "bot",
	description = "All the sub-agents a chat has had, by the prompt each was started for, with what the one clicked did.",
	when = "Simple's side panel only.",
	props = {
		["id"] = "one per chat",
		["chat"] = "the chat's id",
		["wanted"] = "what the pill last asked for, { n, pick }: `pick` a sub-agent's call, or false for the list",
		["view"] = "stands in for the chat's view, for a preview",
		["to"] = "where commands go (default the chat provider)",
	},
	styles = {
		[".subagents-turn"] = { padding = { 12, 8, 4, 8 } },
		[".subagents-details"] = { border = "top", border_color = "border" },
	},
	example = {
		id = "example",
		chat = "a",
		to = "parent",
		view = { subagents = {
			{ call_id = "a", label = "Compare driving routes", status = "done", took = "1m 20s", turn = "e1", prompt = "Plan a drive past the lights" },
			{ call_id = "b", label = "Look up the weather", status = "failed", took = "12s", turn = "e1" },
			{ call_id = "c", label = "Find parking near each stop", status = "running", detail = "Searching: street parking", took = "1m 05s", turn = "e9", prompt = "Where can we park?" },
		} },
	},

	init = function(previous: State?): State
		return previous or { heard = 0, only = "all" }
	end,

	update = function(state: State, msg: any, props: Props): State?
		if type(msg) ~= "table" then
			return nil
		elseif msg.only then
			state.only = msg.only
		elseif msg.pick then
			said(props, state, if picked(props, state) == msg.pick then nil else msg.pick)
		elseif msg.close_details then
			said(props, state, nil)
		else
			return nil
		end
		return state
	end,

	build = function(props: Props, state: State, app: any)
		local view = chat_view(props, app) or {}
		local agents: { any } = view.subagents or {}
		local open = picked(props, state)
		local counts: { [string]: number } = {}
		local shown: any = nil
		for _, agent in agents do
			counts[agent.status] = (counts[agent.status] or 0) + 1
			if agent.call_id == open then
				shown = agent
			end
		end
		-- A filter with nothing left to show gives way to all.
		local only = if #agents > MANY and (counts[state.only] or 0) > 0 then state.only else "all"

		-- By prompt, oldest first, as they are told; drawn from the last.
		local turns: { { prompt: string?, rows: { any } } } = {}
		local turn: any = nil
		for index, agent in agents do
			if index == 1 or agent.turn ~= turn then
				turn = agent.turn
				table.insert(turns, { prompt = agent.prompt, rows = {} })
			end
			if only == "all" or agent.status == only then
				table.insert(turns[#turns].rows, subagent_row {
					agent = agent,
					detail = agent.status == "running" or agent.status == "failed",
					selected = agent.call_id == open,
					msg = { pick = agent.call_id },
				})
			end
		end
		local list: { any } = {}
		for index = #turns, 1, -1 do
			local group = turns[index]
			if #group.rows > 0 then
				table.insert(list, ui.row {
					class = "subagents-turn",
					shrink = false,
					gap = "small",
					ui.column { grow = true, width = 0, ui.text { group.prompt or "Before the first message", size = "small", weight = "medium", tone = "muted", truncate = true, tooltip = group.prompt } },
					#group.rows > 1 and ui.text { tostring(#group.rows), size = "small", tone = "muted" },
				})
				for _, row in group.rows do
					table.insert(list, row)
				end
			end
		end
		local before = view.subagents_before or 0
		if before > 0 then
			table.insert(list, ui.row { justify = "center", shrink = false, style = { padding = 10 }, ui.text { `{before} earlier ones are not listed`, size = "small", tone = "muted" } })
		end

		local options: { any } = { { id = "all", label = "All", count = #agents } }
		for _, status in { "running", "failed" } do
			if counts[status] then
				table.insert(options, { id = status, label = if status == "running" then "Running" else "Failed", count = counts[status] })
			end
		end
		return ui.column {
			grow = true,
			gap = "none",
			#agents > MANY and #options > 1 and ui.row {
				shrink = false,
				style = { padding = { 10, 10, 0, 10 } },
				segmented { options = options, selected = only, event = "only", small = true },
			},
			ui.column { grow = true, height = 0, gap = "none", scroll = true, style = { padding = { 0, 6, 8, 6 } }, table.unpack(list) },
			shown and ui.column {
				class = "subagents-details",
				grow = true,
				height = 0,
				gap = "none",
				subagent_details { id = `did-{shown.call_id}`, chat = props.chat, agent = shown, opened = view.opened, to = props.to },
			},
		}
	end,
}
