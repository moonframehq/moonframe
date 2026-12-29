-- The page a plugin shows beside a chat, where the chat's own window goes: the
-- mods of the region `stage`. Each says on the topic `simple/stage` which chats
-- have it, `{ windows = { "window-3" } }`, by their window's names.
--
-- `plugin_stage { data = true }` gives the functions the shell uses.

local make_room = use "make-room"

-- The page leads, and the chat steps aside.
local PLACE = { chat = "right", width = 340 }

-- The host supplies by. A plugin putting its page away only clears its own list.
local function hear(told: any, value: any)
	if type(value) ~= "table" or type(value.by) ~= "string" then
		return
	end
	told[value.by] = if type(value.windows) == "table" and #value.windows > 0 then value.windows else nil
end

local function has(told: any, members: { string }, window: string?): boolean
	if not window or not told then
		return false
	end
	for _, name in members do
		local windows = told[name]
		if windows and table.find(windows, window) then
			return true
		end
	end
	return false
end

local all = { hear = hear, has = has, place = PLACE }

return component {
	title = "Plugin Stage",
	category = "Simple",
	icon = "panel-left",
	description = "What a plugin shows beside a chat, as large as the chat's own window.",
	when = "Simple's shell only.",
	props = {
		["data"] = "gives the functions",
		["n"] = "names the chat, so each asks for room once",
		["width"] = "how wide the app's window grows, at least",
		["height"] = "how high it grows, at least",
	},
	example = { n = 1, width = 1180, height = 760 },

	build = function(props: any): any
		if props.data then
			return all
		end
		return ui.column {
			grow = true,
			gap = "none",
			make_room { id = `stage-{props.n}`, width = props.width, height = props.height },
			ui.region { name = "stage" },
		}
	end,
}
