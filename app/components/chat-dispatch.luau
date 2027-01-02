-- The host captures the drawn state immediately and reads hidden parts
-- off the UI thread. Only Simple requests a checkpoint with a prompt.
local picks: any = use "chat-picks" {}

local function prompt(props: any, state: any, id: string, agent: string?, draft: any, sends: { any }, first: any?)
	local command = picks.prompt(state, props, id, agent, draft)
	local branch = props.branch
	table.insert(sends, { to = props.to or "provider:chat", msg = command })
	if branch and not props.to and not props.view then
		command.checkpoint = true
		if first then
			command.state = first.state
		elseif branch.mod then
			local ticket = string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
			command.snapshot_id = ticket
			table.insert(sends, { to = "app:window-state", msg = { mod = branch.mod, id = "shown", reply = { prompt_state = ticket, chat = id } } })
		end
	end
end

local function started(props: any, state: any, msg: any, sends: { any })
	if not msg.ok or not msg.chat then
		if state.waiting and state.waiting.agent == "moltis" then picks.restore(state) end
		state.error, state.waiting = msg.error or "The chat could not start", nil
		return
	end
	state.chat = msg.chat
	local waiting = state.waiting
	if props.started ~= nil then
		local told = if type(props.started) == "table" then table.clone(props.started) else { msg = props.started }
		told.chat, told.cwd, told.state = msg.chat, msg.cwd, msg.state
		told.prompt = waiting and waiting.prompt
		table.insert(sends, { to = "parent", msg = told })
	end
	state.picks, state.host, state.servers, state.waiting = nil, nil, nil, nil
	if waiting then prompt(props, state, msg.chat, waiting.agent, waiting, sends, msg) end
end

local actions = { prompt = prompt, started = started }

return component {
	title = "Chat Dispatch",
	category = "Data",
	icon = "send",
	description = "Prepares prompts and handles a chat's first message.",
	when = "Inside agent-chat.",
	props = {},
	example = { shows = true },
	build = function(props: any): any
		return if props.shows then ui.text "Chat delivery" else actions
	end,
}
