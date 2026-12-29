-- Stacked, a layout for Simple: the open chats as sheets that slide over each
-- other. Each keeps a strip at its left, the current one is whole, and the one
-- before it shows as far as there is room. It only says how wide each is:
-- Simple draws them, and tells it nothing said in them
-- (apps/simple/README.md, "A layout").

local STRIP = 38
local CHAT = 480 -- how wide the current chat is, at least, beside another
local PEEK = 220 -- the least of another chat worth showing

type Chat = { chat: number, current: boolean?, window: boolean? }
type Ask = { layout: string, width: number, height: number, chats: { Chat } }

local function columns(ask: Ask): { any }
	local at = 1
	for index, chat in ask.chats do
		at = if chat.current then index else at
	end
	-- What is left once each has its strip.
	local room = ask.width - STRIP * #ask.chats
	local current = ask.chats[at]
	-- The one before it, or after it when it is the first.
	local other = if at > 1 then at - 1 else 2
	local peek = 0
	if ask.chats[other] and not (current and current.window) then
		peek = room - math.max(CHAT, math.floor(room * 0.55))
		peek = if peek < PEEK then 0 else peek
	end
	local out: { any } = {}
	for index, chat in ask.chats do
		local inside = if index == at then room - peek elseif index == other then peek else 0
		table.insert(out, {
			chats = { chat.chat },
			strip = STRIP,
			width = STRIP + inside,
			-- Laid out as wide as it is when current, so its lines stay as they
			-- are while the current one covers the end of them.
			full = if index == other and peek > 0 then STRIP + room - peek else nil,
		})
	end
	return out
end

return mod {
	title = "Stacked",
	region = "layout",
	tab = { title = "Stacked", icon = "gallery-horizontal-end", props = { about = "The open chats as sheets that slide over each other, each with a strip at its left." } },
	subscribe = { "simple/layout" },

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "simple/layout" and type(msg.value) == "table" and msg.value.layout == "stacked" then
			return state, { { to = "topic:simple/arranged", msg = { layout = "stacked", columns = columns(msg.value) } } }
		end
		return state
	end,

	view = function()
		return ui.row {} -- nothing: Simple draws the chats
	end,
}
