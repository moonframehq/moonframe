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
-- more.
local function drawing(key: string): string
	local hash = 5381
	for index = 1, #key do
		hash = (hash * 33 + string.byte(key, index)) % 4294967296
	end
	return `drawing-{hash}`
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
