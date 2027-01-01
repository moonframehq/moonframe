-- How Simple asks an agent something in a chat nobody sees: for ideas
-- (components/simple-ideas), or what to remember (the Memories plugin).
-- The `chat` provider answers only the instance that started a chat, so each
-- starts and ends its own; what they share is how one may run, and when it
-- has answered.

-- The choice of `picker` whose id is the first of `wanted` it offers, by
-- its whole id or, with `loose`, by a part of it.
local function choose(picker: any, wanted: { string }, loose: boolean?): any
	for _, want in wanted do
		for _, choice in (picker and picker.choices) or {} do
			local id = string.lower(choice.id or "")
			if id == want or (loose and string.find(id, want, 1, true)) then
				return choice
			end
		end
	end
	return nil
end

-- What a chat is to start with, `{ agent, mode, model?, name }`, or nil where
-- none may. `name` says who hears what is asked.
local function plan(service: any): any
	if not service or service.available == false then
		return nil
	end
	local agent = service.default or "claude"
	local controls = (service.controls or {})[agent] or {}
	-- Nobody sees this chat, so it may never act unasked, nor stop to ask:
	-- a mode that denies what it would ask, else one that only reads. Without
	-- one, a start with no mode would take the user's last pick, which may
	-- allow everything, so there is no run. Claude's modes are known before
	-- it first ran: the provider starts it with `--permission-mode plan`
	-- (crates/moonframe-chat/src/asks.rs). Others offer theirs once they ran.
	local picked = choose(controls.mode, { "dontask", "plan", "read-only" })
	local mode: string? = if picked then picked.id elseif agent == "claude" then "plan" else nil
	if not mode then
		return nil
	end
	-- A quick model is enough for a few lines.
	local model = choose(controls.model, { "sonnet", "haiku" }, true)
	local name = controls.name or agent
	if model and model.name then
		name = `{name} ({model.name})`
	end
	return { agent = agent, mode = mode, model = model and model.id, name = name }
end

-- Why there is no `plan`, for the user; nil while that may still change by
-- itself: just after launch the installed agents are not looked for yet.
local function why_not(service: any): string?
	if not service or plan(service) then
		return nil
	elseif service.available == false then
		return service.reason or "No agent can be started."
	elseif #(service.agents or {}) == 0 then
		return nil
	end
	local agent = service.default or "claude"
	local name = ((service.controls or {})[agent] or {}).name or agent
	return `New chats now start with {name}, which has offered no mode that only reads. Have one chat with it first, or let new chats start with another agent.`
end

-- The message that starts it, in a folder of its own, `cwd`: under the user's
-- but not in `mods`, so its agent can never write a window and no list of
-- chats shows it.
local function start(planned: any, cwd: string, brief: string, id: string): any
	return {
		to = "provider:chat",
		msg = {
			start = planned.agent,
			cwd = cwd,
			mode = planned.mode,
			settings = if planned.model then { model = planned.model } else nil,
			context = brief,
			id = id,
		},
	}
end

-- What the chat came to: its answer's text, `false` if it can't, nil while
-- it works.
-- Also tell the owner whether the chat is listed and working. A missing
-- chat after it was listed, or an empty completed turn, ends the request.
local function status(service: any, id: string, detectEmpty: boolean?): (any, boolean, boolean)
	for _, chat in (service and service.chats) or {} do
		if chat.id ~= id then
			continue
		end
		if chat.status == "failed" or chat.status == "ended" then
			return false, true, false
		end
		local view = chat.view
		if not view then
			return nil, true, false
		end
		-- It wants a tool, which nobody is there to allow.
		if #(view.permissions or {}) > 0 or view.status == "failed" or view.status == "exited" then
			return false, true, false
		end
		if view.status ~= "idle" then
			return nil, true, true
		end
		local rows = view.rows or {}
		local refused = false
		for index = #rows, 1, -1 do
			local row = rows[index]
			if row.type == "answer" then
				return (if row.streaming then nil else row.text or ""), true, true
			elseif row.type == "user" then
				if detectEmpty then
					return false, true, false
				end
				break
			end
			-- Signed out or over its limit, an agent answers nothing: only a
			-- notice says why, and the chat is idle again.
			refused = refused or (row.type == "notice" and row.level == "error")
		end
		return (if refused then false else nil), true, false
	end
	return nil, false, false
end

local function answer(service: any, id: string): any
	return (status(service, id))
end

local all = { plan = plan, why_not = why_not, start = start, answer = answer, status = status }

return component {
	title = "Quiet Chat",
	category = "Simple",
	icon = "message-square",
	description = "The functions that start a chat nobody sees, in a mode that never acts, and read its answer; it draws nothing.",
	when = "Inside `simple-ideas`, `learn-chats` and `learn-year` only.",
	props = {},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Asks an agent in the background", tone = "muted" } else all
	end,
}
