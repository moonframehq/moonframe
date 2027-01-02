local chat_lookup = use "chat-lookup"
local lookup: any = chat_lookup {}

type State = {
	heard: number, titles: { [string]: string }, selected: string?,
	serial: number, pending: string?, result: any,
}

local function status(chat: any): string
	local turn = chat.view and chat.view.status
	if chat.status == "starting" or chat.status == "reconnecting" then
		return "Starting"
	elseif chat.status == "live" and chat.waiting then
		return if chat.asks == "permission" then "Permission" else "Needs you"
	elseif chat.status == "failed" or (chat.status == "live" and turn == "failed") then
		return "Failed"
	elseif chat.status == "live" and (turn == "working" or turn == "starting") then
		return "Working"
	elseif chat.unread then
		return "New reply"
	elseif chat.status == "ended" or turn == "exited" then
		return "Ended"
	end
	return "Idle"
end

local function clip(text: string, limit: number): string
	if #text <= limit then
		return text
	end
	return string.sub(text, 1, (utf8.offset(text, 0, limit + 1) or 1) - 1) .. "…"
end

-- Only the selected desk gets answer text. Never copy it into saved state.
local function latest(view: any): string?
	local rows = view.rows or {}
	for i = #rows, 1, -1 do
		local row = rows[i]
		if row.type == "user" then
			break
		elseif row.type == "answer" and row.text then
			return clip(row.text, 1200)
		elseif row.type == "tools" and row.status == "running" and row.current then
			return clip(row.current, 200)
		end
	end
	return nil
end

local function update(state: State, msg: any, props: any): (State?, { any }?)
	if type(msg) ~= "table" then
		return nil, nil
	end
	local value = msg.value
	if msg.topic == "simple/chats" and type(value) == "table" then
		state.heard, state.titles = value.heard or 0, value.titles or {}
	elseif msg.asked and msg.asked == state.pending and not msg.ok then
		state.result = { key = msg.asked, error = msg.error or "Request refused" }
		state.pending = nil
	elseif msg.topic == "shell/poked" and type(value) == "table" and state.pending and value.key == state.pending and value.by == "shift" then
		state.result = { key = value.key, error = if value.ok then nil else value.error or "Could not send" }
		state.pending = nil
	elseif props and props.shown and msg.page == "floor" and type(msg.data) == "table" then
		local data = msg.data
		if data.action == "new" then
			return state, { { to = "topic:simple/open", msg = { new = true, n = state.heard + 1 } } }
		elseif data.action == "select" then
			state.selected = if type(data.id) == "string" then data.id else nil
		elseif not state.selected or data.id ~= state.selected then
			return nil, nil
		elseif data.action == "open" then
			return state, { { to = "topic:simple/open", msg = {
				chat = state.selected, window = data.window, n = state.heard + 1, confirm = true,
			} } }
		elseif data.action == "send" and type(data.text) == "string" and not state.pending then
			state.serial += 1
			local key = tostring(state.serial)
			state.pending = key
			return state, { { to = "app:poke-chat", msg = {
				chat = state.selected, text = data.text, key = key, reply = { asked = key },
			} } }
		end
	else
		return nil, nil
	end
	return state, nil
end

return mod<<State>> {
	title = "Shift",
	region = "activity",
	tab = { title = "Shift", icon = "orbit" },
	guarded = true,
	subscribe = { "simple/chats", "shell/poked" },
	init = function(previous: any): State
		return { heard = 0, titles = {}, serial = if previous then previous.serial or 0 else 0 }
	end,
	update = update,
	view = function(state, app, props: any)
		if not (props and props.shown) then
			return ui.column {}
		end
		local service: any = app.chat or {}
		local profile = string.match(service.cwd or "", "^(.+/)mods/*$")
		local desks: { any } = {}
		local outline = {}
		for _, chat in service.chats or {} do
			if chat.owner ~= "shell" or not chat.id or chat.agent == "Mockup" then
				continue
			end
			local path = chat.cwd or ""
			local window = lookup.window_number(path)
			if not window and (path == "" or (profile and string.sub(path, 1, #profile) == profile)) then
				continue
			end
			local view = chat.view or {}
			local title = clip(view.title or state.titles[chat.id] or "New chat", 100)
			local word = status(chat)
			table.insert(outline, `{title} · {word}`)
			table.insert(desks, {
				id = chat.id, window = window or 0, title = title, status = word, agent = chat.agent or "Agent",
				answer = if chat.id == state.selected and not service.list_only then latest(view) else nil,
			})
		end
		if #desks == 0 then
			table.insert(outline, "Start a chat to bring your first agent on deck.")
		end
		local summary = table.concat(outline, "\n")
		if not (app.capabilities and app.capabilities["web-view"]) then
			return ui.column { ui.text { "Shift needs a macOS build with web views." }, ui.text { summary } }
		end
		return ui.web_view {
			id = "floor", folder = "../../web", outline = summary,
			data = { desks = desks, result = state.result, pending = state.pending, restricted = service.list_only },
		}
	end,
}
