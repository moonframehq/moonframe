-- Hands the answers a chat's agent writes to `voice-mode`, which has them read
-- aloud: only those that begin after this is first drawn, each as it grows. It
-- draws nothing, and is drawn only while the voice is on: the chats are copied
-- to what hears them with each word an answer streams.

type State = {
	-- The conversation up to the row `known` was there before, or is read.
	begun: boolean,
	known: string?,
	-- How much of each later answer was handed over, and whether it was done.
	told: { [string]: string },
}

local function rows_of(service: any, id: string?): { any }
	for _, chat in if id and service then service.chats or {} else {} do
		if chat.id == id then
			return (chat.view and chat.view.rows) or {}
		end
	end
	return {}
end

-- The rows after `known`; all of them when it is not there.
local function first_new(rows: { any }, known: string?): number
	for index = #rows, 1, -1 do
		if known ~= nil and rows[index].key == known then
			return index + 1
		end
	end
	return 1
end

return component {
	title = "Voice Answers",
	category = "Simple",
	icon = "audio-lines",
	description = "The ear of `voice-mode` for what a chat's agent answers; it draws nothing.",
	when = "Inside `voice-mode` only.",
	props = {
		["id"] = "one per conversation held aloud",
		["chat"] = "the `app.chat` chat, once started",
	},
	example = { id = "example" },
	subscribe = { "provider/chat" },

	init = function(previous: State?, _props: any, restored: boolean): State
		if previous and not restored then
			return previous
		end
		return { begun = false, known = nil, told = {} }
	end,

	update = function(state: State, msg: any, props: any): (State?, { any }?)
		if type(msg) ~= "table" or msg.topic ~= "provider/chat" then
			return nil, nil
		end
		local rows = rows_of(msg.value, props.chat)
		if not state.begun then
			state.begun = true
			state.known = rows[#rows] and rows[#rows].key
			return state, nil
		end
		local sends: { any } = {}
		local settled = true
		for index = first_new(rows, state.known), #rows do
			local row = rows[index]
			local done = row.streaming ~= true
			if row.type == "answer" and row.key ~= nil then
				local key = tostring(row.key)
				local stamp = `{#(row.text or "")}{if done then "." else ""}`
				if state.told[key] ~= stamp then
					state.told[key] = stamp
					table.insert(sends, { to = "parent", msg = { say = key, text = row.text or "", done = done } })
				end
			end
			-- Never looked at again, so a long talk costs no more than a short one.
			settled = settled and done and row.live ~= true and index < #rows
			if settled and row.key ~= nil then
				state.known = row.key
				state.told[tostring(row.key)] = nil
			end
		end
		return state, sends
	end,

	build = function(): any
		return ui.row { float = "top-left", width = 0, shrink = false }
	end,
}
