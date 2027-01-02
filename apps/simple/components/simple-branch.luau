-- The guarded shell owns the request and reply. Changing chats while a
-- copy is starting must not redirect another chat's composer or window.
local look: any = use "chat-lookup" {}

local function hear(state: any, msg: any, open: any): { any }?
	local here = look.current(state)
	local branch = state.branch
	if msg.branch ~= nil then
		if not msg.branch then
			state.branch = nil
		elseif here and here.chat == msg.branch.chat then
			state.branch = msg.branch
		end
		return nil
	end
	if msg.branch_loaded then
		if branch and branch.chat == msg.branch_loaded and branch.draft then state.branch = nil end
		return nil
	end
	if type(msg.reply) == "table" and msg.reply.simple_branch then
		local matches = branch and branch.waiting == msg.reply.simple_branch
		if not msg.ok then
			if matches then
				branch.waiting, branch.error = nil, msg.error
			else
				state.refused = msg.error
			end
			return nil
		end
		local number = look.window_number(msg.cwd)
		if not number then return nil end
		local sends = {}
		if matches and here and here.chat == branch.chat then
			-- A launcher draft already owns last + 1. Keep it there.
			state.seats = state.seats or { top = 0 }
			state.seats.kept = state.seats.kept or state.last + 1
			sends = open(state, { chat = msg.chat, window = number, title = msg.title }, false, true)
			state.branch = if msg.draft then { chat = msg.chat, draft = msg.draft } else nil
		end
		if msg.state then
			table.insert(sends, { to = "app:window-restore", msg = { mod = `window-{number}`, id = "shown", state = msg.state } })
		end
		return sends
	end
	if not here or not branch or here.chat ~= branch.chat then return nil end
	local start = msg.branch_start or msg.branch_snapshot
	if not start or start.branch_from ~= here.chat then return nil end
	if msg.branch_start then
		if branch.waiting then return nil end
		branch.waiting, branch.error = string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff)), nil
		start.id = { simple_branch = branch.waiting }
		if not start.before then
			return { { to = "app:window-state", msg = { mod = `window-{here.window}`, id = "shown", reply = { branch_snapshot = start } } } }
		end
	elseif not branch.waiting or start.id.simple_branch ~= branch.waiting then
		return nil
	end
	start.state = msg.state
	return { { to = "provider:chat", msg = start } }
end

return component {
	title = "Conversation Branches",
	category = "Simple",
	icon = "git-branch",
	description = "Fork before a sent prompt or copy the current chat.",
	when = "Simple's chat and shell.",
	props = { ["data"] = "Return the shell handlers" },
	example = {},
	build = function(props: any): any
		return if props.data then { hear = hear } else ui.text "Conversation branches"
	end,
}
