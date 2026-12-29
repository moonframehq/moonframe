-- Settings, Chats: how long chats are kept, whether the examples show, and
-- whether a window that breaks is repaired.
-- The `chat` provider takes those from it (`keepers`), so it is `guarded`.

local chat_settings = use "chat-settings"

local PAGE = "chat-settings#page"
-- What each limit an agent may name keeps chats for, in words.
local AGES: { [string]: string } = { ["30"] = "30 days", ["90"] = "90 days", ["365"] = "a year" }
local FIELDS: { [string]: string } = { ["keep-favorites"] = "favorites", ["keep-filed"] = "filed" }

return mod {
	title = "Chats",
	region = "settings",
	order = 5,
	guarded = true,
	tab = { title = "Chats", icon = "history" },
	-- Told as the page shows, to count again what a limit would delete.
	subscribe = { "app/window" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	agents = {
		commands = {
			{ name = "delete_old_chats", about = "Pick when chats are deleted, counted from the last message in each: the old ones go at once, for good.", msg = "days", value = "30, 90 or 365 days, or never", asks = true },
			{ name = "always_keep_favorites", about = "Whether favorites stay however old they are.", msg = "keep-favorites", value = "on or off", asks = true },
			{ name = "always_keep_chats_in_folders", about = "Whether chats in folders stay however old they are.", msg = "keep-filed", value = "on or off", asks = true },
			{ name = "show_examples", about = "Show or hide the example chats in Earlier Chats.", msg = "examples", value = "on or off" },
			{ name = "repair_windows", about = "Whether a chat's window that breaks is repaired by itself.", msg = "mends", value = "on or off" },
		},
		tells = function(_, app)
			local chat = app.chat
			local keep = chat and chat.history and chat.history.keep
			return {
				delete_after_days = if keep and keep.days ~= 0 then keep.days else "never",
				keep_favorites = keep == nil or keep.favorites,
				keep_chats_in_folders = keep == nil or keep.filed,
				examples = chat ~= nil and chat.examples ~= nil and not chat.examples.hidden,
				repair_windows = chat ~= nil and chat.mends == true,
			}
		end,
		question = function(_, _, command: string, value: string?): string?
			if command == "delete_old_chats" then
				local age = AGES[value or ""]
				return if age then `Delete chats {age} after their last message, starting now?` elseif value == "never" then "Stop deleting old chats?" else nil
			end
			local what = if command == "always_keep_favorites" then "favorites" else "chats in folders"
			return if value == "on" then `Always keep {what}, however old?` elseif value == "off" then `Let {what} be deleted when old, like other chats?` else nil
		end,
	},

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state, nil
		elseif msg.topic == "app/window" then
			return state, { { to = PAGE, msg = "look" } }
		elseif msg.msg == "days" and (msg.value == "never" or AGES[msg.value]) then
			return state, { { to = PAGE, msg = { agreed = { days = tonumber(msg.value) or 0 } } } }
		elseif msg.value ~= "on" and msg.value ~= "off" then
			return state, nil
		elseif msg.msg == "examples" then
			return state, { { to = PAGE, msg = { examples = msg.value == "on" } } }
		elseif msg.msg == "mends" then
			return state, { { to = PAGE, msg = { mends = msg.value == "on" } } }
		elseif FIELDS[msg.msg] then
			return state, { { to = PAGE, msg = { agreed = { [FIELDS[msg.msg]] = msg.value == "on" } } } }
		end
		return state, nil
	end,

	view = function(_, app)
		local history = app.chat and app.chat.history
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			chat_settings { id = "page", keep = history and history.keep, examples = app.chat and app.chat.examples, mends = app.chat and app.chat.mends },
		}
	end,
}
