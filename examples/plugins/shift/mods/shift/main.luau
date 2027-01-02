local chat_lookup = use "chat-lookup"
local lookup: any = chat_lookup {}

type Status = "Starting" | "Working" | "Permission" | "Needs you" | "New reply" | "Ended" | "Failed" | "Idle"
type Row = { type: string, text: string?, status: string?, current: string?, live: boolean? }
type View = { status: string?, rows: { Row }? }
type Chat = {
	status: "starting" | "reconnecting" | "live" | "failed" | "ended",
	view: View?, waiting: boolean?, asks: string?, unread: boolean?, error: string?,
}
type Desk = {
	id: string, window: number, title: string, agent: string, status: Status, canSend: boolean, answer: string?,
}
type Pending = { kind: "pending", id: string, key: string }
type Finished = { kind: "finished", id: string, key: string, error: string? }
type Delivery = Pending | Finished
type State = {
	heard: number, titles: { [string]: string }, selected: string?,
	serial: number, delivery: Delivery?,
}

local function status(chat: Chat): (Status, boolean)
	local turn = chat.view and chat.view.status
	if chat.status == "starting" or chat.status == "reconnecting" then
		return "Starting", true
	elseif chat.status == "failed" then
		return "Failed", false
	elseif chat.status == "ended" then
		-- Only the provider's sleeping sessions resume on a follow-up.
		return "Ended", chat.error == "the chat ended while the app was closed"
	elseif turn == "exited" then
		return "Ended", false
	elseif chat.waiting then
		return if chat.asks == "permission" then "Permission" else "Needs you", false
	elseif turn == "failed" then
		return "Failed", false
	elseif turn == "working" or turn == "starting" then
		return "Working", true
	elseif chat.unread then
		return "New reply", true
	end
	return "Idle", true
end

local function clip(text: string, limit: number): string
	if #text <= limit then
		return text
	end
	return string.sub(text, 1, (utf8.offset(text, 0, limit + 1) or 1) - 1) .. "…"
end

-- Only the selected desk gets answer text. Never copy it into saved state.
local function latest(view: View, working: boolean): string?
	local rows = view.rows or {}
	for i = #rows, 1, -1 do
		local row = rows[i]
		if row.type == "user" then
			break
		elseif row.type == "answer" and row.text then
			return clip(row.text, 1200)
		elseif working and row.type == "tools" and row.live and row.status == "running" and row.current then
			return clip(row.current, 200)
		end
	end
	return nil
end

local function finish(request: Pending, problem: string?): Finished
	return { kind = "finished", id = request.id, key = request.key, error = problem }
end

local function update(state: State, msg: any, props: any): (State?, { any }?)
	if type(msg) ~= "table" then
		return nil, nil
	end
	local value = msg.value
	local delivery = state.delivery
	local pending = if delivery and delivery.kind == "pending" then delivery else nil
	if msg.topic == "simple/chats" and type(value) == "table" then
		state.heard, state.titles = value.heard or 0, value.titles or {}
	elseif pending and msg.asked == pending.key and not msg.ok then
		state.delivery = finish(pending, msg.error or "Request refused")
	elseif pending and msg.topic == "shell/poked" and type(value) == "table" and value.key == pending.key and value.by == "shift" then
		state.delivery = finish(pending, if value.ok then nil else value.error or "Could not send")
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
		elseif data.action == "send" and type(data.text) == "string" and not pending then
			state.serial += 1
			local key = tostring(state.serial)
			local request: Pending = { kind = "pending", key = key, id = state.selected }
			state.delivery = request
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
		local desks: { Desk } = {}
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
			local title = clip(lookup.title_of(chat, { title = state.titles[chat.id] }), 100)
			local word, canSend = status(chat)
			table.insert(outline, `{title} · {word}`)
			table.insert(desks, {
				id = chat.id, window = window or 0, title = title, status = word, agent = chat.agent or "Agent",
				canSend = canSend,
				answer = if chat.id == state.selected and not service.list_only then latest(view, word == "Working") else nil,
			})
		end
		if #desks == 0 then
			table.insert(outline, "Start a chat to bring your first agent on deck.")
		end
		local summary = table.concat(outline, "\n")
		if not (app.capabilities and app.capabilities["web-view"]) then
			return ui.column { ui.text { "Shift needs a macOS build with web views." }, ui.text { summary } }
		end
		local delivery = state.delivery
		return ui.web_view {
			id = "floor", folder = "../../web", outline = summary,
			data = {
				desks = desks, restricted = service.list_only,
				result = if delivery and delivery.kind == "finished" then delivery else nil,
				pending = if delivery and delivery.kind == "pending" then delivery else nil,
			},
		}
	end,
}
