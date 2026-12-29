-- Beside, a layout for Simple: as many of the open chats next to each other as
-- fit, all as wide. It only says how wide each is: Simple draws them, and
-- tells it nothing said in them (apps/simple/README.md, "A layout").

local LEAST = 360 -- the narrowest a chat is of use
local WINDOW = 760 -- and one with the window its agent made

type Chat = { chat: number, current: boolean?, window: boolean? }
type Ask = { layout: string, width: number, height: number, whole: number, chats: { Chat } }

local function columns(ask: Ask): { any }
	local at = 1
	for index, chat in ask.chats do
		at = if chat.current then index else at
	end
	local current = ask.chats[at]
	local least = if current and current.window then WINDOW else LEAST
	local others = math.max(math.floor((ask.width - least) / LEAST), 0)
	-- Simple shows no more than `whole` of them.
	local count = math.min(others + 1, #ask.chats, ask.whole)
	-- The ones opened last, or those up to the current one when it is older.
	local first = math.min(#ask.chats - count + 1, at)
	local each = math.floor(ask.width / math.max(count, 1))
	if least == WINDOW then
		each = math.min(each, math.floor((ask.width - WINDOW) / math.max(count - 1, 1)))
	end
	local out: { any } = {}
	for index = first, first + count - 1 do
		local width = if index == at then ask.width - each * (count - 1) else each
		table.insert(out, { chats = { ask.chats[index].chat }, width = width })
	end
	return out
end

return mod {
	title = "Beside",
	region = "layout",
	tab = { title = "Beside", icon = "columns-3", props = { about = "The open chats next to each other, as many as fit." } },
	subscribe = { "simple/layout" },

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "simple/layout" and type(msg.value) == "table" and msg.value.layout == "beside" then
			return state, { { to = "topic:simple/arranged", msg = { layout = "beside", columns = columns(msg.value) } } }
		end
		return state
	end,

	view = function()
		return ui.row {} -- nothing: Simple draws the chats
	end,
}
