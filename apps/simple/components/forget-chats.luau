-- Deletes many chats, for Simple's shell, a few at a time: each takes several
-- messages, and one action may send only so many. The next few go once the
-- chat provider has answered for the last.
--
-- `forget_chats { data = true }` gives the functions. `forget` is the shell's
-- own way to delete one, `(chat, cwd) -> sends`, the first to the provider.
-- What waits is kept here and not in the state, so quitting stops it.

type Chat = { chat: string, cwd: string? }
type Forget = (string, string?) -> { any }

local FEW = 10
local waiting: { Chat } = {}
-- Those asked for and not answered yet, and how many.
local asked: { [string]: boolean } = {}
local left = 0

local function go(forget: Forget): { any }
	local sends: { any } = {}
	asked, left = {}, 0
	while left < FEW and #waiting > 0 do
		local chat = table.remove(waiting) :: Chat
		local own = forget(chat.chat, chat.cwd)
		own[1].msg.id = `forgot:{chat.chat}`
		asked[chat.chat] = true
		left += 1
		table.move(own, 1, #own, #sends + 1, sends)
	end
	return sends
end

local function start(chats: { Chat }, forget: Forget): { any }
	-- The last goes first, so the newest chat does.
	for index = #chats, 1, -1 do
		table.insert(waiting, chats[index])
	end
	return go(forget)
end

-- The provider answered for one. `list` is where to say it was not deleted.
local function heard(msg: any, forget: Forget, list: string?): { any }
	local chat = string.sub(msg.reply, 8)
	local sends: { any } = {}
	if asked[chat] then
		asked[chat] = nil
		left -= 1
		if left == 0 then
			sends = go(forget)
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
