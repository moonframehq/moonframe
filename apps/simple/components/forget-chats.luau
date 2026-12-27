-- Deletes many chats, for Simple's shell, a few at a time: each takes several
-- messages, and one action may send only so many. The next few go once the
-- chat provider has answered for the last.
--
-- `forget_chats { data = true }` gives the functions. `forget` is the shell's
-- own way to delete one, `(state, chat, window) -> (state, sends)`, the first
-- of them to the provider; it is given the shell's `state`.
-- What waits is kept here and not in the state, so quitting stops it.

type Chat = { chat: string, window: number? }
type Forget = (any, string, number?) -> (any, { any })

local FEW = 10
local waiting: { Chat } = {}
-- Those asked for and not answered yet, and how many.
local asked: { [string]: boolean } = {}
local left = 0

local function go(state: any, forget: Forget): { any }
	local sends: { any } = {}
	asked, left = {}, 0
	while left < FEW and #waiting > 0 do
		local chat = table.remove(waiting) :: Chat
		local _, own = forget(state, chat.chat, chat.window)
		own[1].msg.id = `forgot:{chat.chat}`
		asked[chat.chat] = true
		left += 1
		table.move(own, 1, #own, #sends + 1, sends)
	end
	return sends
end

-- `chats` is a line each, `<id> <window>`: as tables, a few thousand would be
-- more values than a message may hold.
local function start(chats: string, state: any, forget: Forget): { any }
	local lines = string.split(chats, "\n")
	-- The last goes first, so the newest chat does.
	for index = #lines, 1, -1 do
		local id, window = string.match(lines[index], "^(%S+) (%d*)$")
		if id then
			table.insert(waiting, { chat = id, window = tonumber(window or "") })
		end
	end
	return go(state, forget)
end

-- The provider answered for one. `list` is where to say it was not deleted.
local function heard(msg: any, state: any, forget: Forget, list: string?): { any }
	local chat = string.sub(msg.reply, 8)
	local sends: { any } = {}
	if asked[chat] then
		asked[chat] = nil
		left -= 1
		if left == 0 then
			sends = go(state, forget)
		end
	end
	-- One that is not there was deleted elsewhere.
	if list and not msg.ok and msg.error ~= "no such chat" then
		table.insert(sends, { to = list, msg = { not_gone = chat, error = msg.error } })
	end
	return sends
end

local all = { start = start, heard = heard }

return component {
	title = "Forget Chats",
	category = "Simple",
	icon = "trash-2",
	description = "Deletes many chats, a few at a time; it draws nothing.",
	when = "Simple's shell only.",
	props = { ["data"] = "gives the functions" },
	example = {},

	build = function(props: any): any
		return if props.data then all else ui.text { "Deletes many chats", tone = "muted" }
	end,
}
