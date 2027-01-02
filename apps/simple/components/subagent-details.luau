-- What one sub-agent did: its steps as they come, and what it answered. The
-- chat provider shares those only of the ones a view has open, so this says as
-- it comes and goes.

local chat_markdown = use "chat-markdown"
local icon_button = use "icon-button"

type Props = { id: string?, chat: string, agent: any, opened: { any }?, to: string? }
type State = { steps: boolean? }

local ICONS: { [string]: string } = {
	delete = "trash-2",
	edit = "pencil",
	execute = "terminal",
	fetch = "globe",
	move = "replace",
	read = "file-text",
	search = "search",
	subagent = "bot",
	think = "brain",
}
-- What Sheprd lists of one sub-agent's steps, the first ones.
local LISTED = 64

local function tell(props: Props, msg: any): { any }
	return { { to = props.to or "provider:chat", msg = msg } }
end

local function step_line(step: any): any
	local running = step.status == "running" or step.status == "pending"
	return ui.row {
		gap = "small",
		align = "center",
		shrink = false,
		tooltip = step.title,
		ui.icon {
			name = (if step.status == "failed" then "circle-x" else ICONS[step.kind] or "settings-2") :: any,
			size = "small",
			class = if step.status == "failed" then "subagent-failed" elseif running then "subagent-running" else "subagent-muted",
		},
		ui.column { grow = true, width = 0, ui.text { (string.gsub(step.title, "`", "")), size = "small", tone = if running then nil else "muted", truncate = true } },
	}
end

return component {
	title = "Sub-agent Details",
	category = "Simple",
	icon = "bot",
	description = "What one of a chat's sub-agents did: its steps as they come, what it answered, and Stop while it runs.",
	when = "Simple's `subagents-panel`, which hears `{ close_details = true }`.",
	props = {
		["id"] = "one per sub-agent, so each is asked for as it opens",
		["chat"] = "the chat's id",
		["agent"] = "one of the chat view's `subagents`",
		["opened"] = "the view's `opened`: { call_id, steps, earlier, result? }",
		["to"] = "where commands go (default the chat provider)",
	},
	example = {
		id = "example",
		chat = "a",
		to = "parent",
		agent = { call_id = "a", label = "Compare driving routes", status = "done", took = "1m 20s" },
		opened = { { call_id = "a", earlier = 0, result = "Going **north to south** saves 18 minutes.", steps = {
			{ kind = "search", title = "Search for road closures", status = "done" },
			{ kind = "fetch", title = "Read the city's traffic page", status = "done" },
		} } },
	},

	init = function(previous: State?, props: Props): (State, { any })
		return previous or {}, tell(props, { open_subagent = props.agent.call_id, chat = props.chat })
	end,

	leave = function(_state: State, props: Props): { any }
		return tell(props, { close_subagent = props.agent.call_id, chat = props.chat })
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "steps" then
			-- Folded once it has answered, until the user says.
			state.steps = if state.steps == nil then props.agent.status == "done" else not state.steps
			return state, nil
		elseif msg == "stop" and props.agent.status == "running" and props.agent.stoppable then
			return state, tell(props, { stop_activity = props.agent.call_id, chat = props.chat })
		end
		return nil, nil
	end,

	build = function(props: Props, state: State)
		local agent = props.agent
		local did: any = nil
		for _, one in props.opened or {} do
			if one.call_id == agent.call_id then
				did = one
			end
		end
		local lines: { any } = {}
		local open = if state.steps == nil then agent.status ~= "done" else state.steps
		local count = if did then #did.steps + did.earlier else 0
		if did and open then
			if did.earlier > 0 then
				table.insert(lines, ui.text { `{did.earlier} earlier steps`, size = "small", tone = "muted" })
			end
			for _, step in did.steps do
				table.insert(lines, step_line(step))
			end
			if count >= LISTED then
				table.insert(lines, ui.text { `Only its first {LISTED} steps are listed.`, size = "small", tone = "muted", wrap = true })
			end
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				shrink = false,
				align = "center",
				gap = "small",
				style = { padding = { 8, 8, 4, 14 } },
				ui.column { grow = true, width = 0, ui.text { agent.label, size = "small", weight = "semibold", truncate = true, tooltip = agent.label } },
				agent.status == "running" and agent.stoppable and ui.button { "Stop", small = true, variant = "outline", msg = "stop" },
				icon_button { icon = "x", size = "small", tooltip = "Close", to = "parent", msg = { close_details = true } },
			},
			ui.column {
				grow = true,
				height = 0,
				gap = "small",
				scroll = true,
				style = { padding = { 0, 14, 14, 14 } },
				agent.detail and (agent.status == "running" or not (did and did.result)) and ui.text { agent.detail, size = "small", tone = "muted", wrap = true },
				agent.status == "unknown" and ui.text { "It worked in the background, and its agent does not say how it ended.", size = "small", tone = "muted", wrap = true },
				count > 0 and ui.row {
					shrink = false,
					ui.button { `{count} {if count == 1 then "step" else "steps"}`, icon = if open then "chevron-down" else "chevron-right", small = true, variant = "ghost", msg = "steps" },
				},
				ui.column { gap = "small", shrink = false, table.unpack(lines) },
				did and did.result and ui.column { shrink = false, chat_markdown { text = did.result, to = "shell", link = "link" } },
				did and count == 0 and not agent.detail and not did.result and agent.status ~= "unknown" and ui.text { if agent.status == "running" then "No steps yet." else "It left nothing to show.", size = "small", tone = "muted" },
			},
		}
	end,
}
