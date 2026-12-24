-- A drawing beside your work: one for each chat in Simple, one for each
-- project in the starter app. The app keeps them; this mod only says which
-- one is in front.

local excalidraw = use "excalidraw"

type State = {
	-- The chat Simple shows; nil in an app that has not told of any.
	chat: string?,
	simple: boolean,
}

-- A drawing's id takes only letters, digits, `-` and `_`, and a folder has
-- more. Two hashes, as names alike (`ab`, `bA`) often share one of them, and
-- two folders must not share a drawing.
local function drawing(key: string): string
	local one, two = 5381, 52711
	for index = 1, #key do
		local byte = string.byte(key, index)
		one = (one * 33 + byte) % 4294967296
		two = (two * 65599 + byte) % 4294967296
	end
	return string.format("drawing-%08x%08x", one, two)
end

return mod<<State>> {
	region = "right",
	title = "Excalidraw",
	tab = { title = "Draw", icon = "pencil" },
	subscribe = { "simple/chats" },

	init = function()
		-- Told again as it loads, by Simple alone.
		return { simple = false }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "simple/chats" then
			state.simple = true
			state.chat = msg.value and msg.value.current
		end
	end,

	view = function(state, app)
		local root = app.docs and app.docs.root
		local key = if state.simple then `chat:{state.chat or ""}` else `project:{root or ""}`
		return excalidraw { id = drawing(key) }
	end,
}
