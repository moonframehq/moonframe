-- Keep the library outside agent controls and app.chat. Run in a fresh slot
-- through the same pickers and first-prompt path as a hand-written message.
local seats: any = use "chat-seats" { data = true }

local function hear(state: any, msg: any, shown: any, shell: any): { any }?
	if type(msg) == "table" and msg.workflow_run then
		local run = msg.workflow_run
		state.workflow = nil
		shell.fresh(state)
		seats.reserve(state)
		state.history, state.roomy, state.begin = false, true, run
		state.seed = run.seed and run.seed.id
		return { { to = "app:grow", msg = shell.chat } }
	end
	if type(msg) == "table" and msg.workflow_close then
		state.workflow = nil
		return shell.give_back(state)
	end
	local draft = msg == "save-workflow"
	state.workflow = { chat = draft and shown and shown.chat or nil, draft = draft }
	return { { to = "app:grow", msg = { width = 680, height = 680 } } }
end

local function begun(state: any): { any }?
	local run = state.begin
	state.begin = nil
	if not run then return nil end
	local to = `agent-chat#talk-{state.last + 1}`
	if type(run) == "string" then return { { to = to, msg = { suggest = run } } } end
	local sends: { any } = {}
	if run.model then
		table.insert(sends, { to = to, msg = { picks_for = run.agent, [`pick:setting:{run.model.id}`] = run.model.choice } })
	end
	if run.servers then
		table.insert(sends, { to = to, msg = { picked_servers = run.servers } })
	end
	table.insert(sends, { to = to, msg = { picks_for = run.agent, suggest = run.prompt } })
	return sends
end

return component {
	title = "Workflow Actions",
	category = "Simple",
	icon = "workflow",
	description = "Open Simple’s workflow library and start a new chat with the reviewed inputs.",
	when = "Simple’s guarded shell only.",
	props = { ["data"] = "true for the shell helpers" },
	example = {},
	build = function(props: any): any
		return if props.data then { hear = hear, begun = begun } else ui.row {}
	end,
}
