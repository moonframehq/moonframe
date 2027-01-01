-- Settings, Chats: a new chat from any app (macOS menu bar and shortcut), how
-- long chats are kept, whether the examples show, and whether a window that
-- breaks is repaired. The `chat` provider takes these from it (`keepers`), so
-- it is `guarded`.

local chat_settings = use "chat-settings"

type State = { recording: boolean, problem: string? }

local PAGE = "chat-settings#page"
-- What each limit an agent may name keeps chats for, in words.
local AGES: { [string]: string } = { ["30"] = "30 days", ["90"] = "90 days", ["365"] = "a year" }
local FIELDS: { [string]: string } = { ["keep-favorites"] = "favorites", ["keep-filed"] = "filed" }

local function ask(msg: any): { any }
	msg.id = "quick-chat"
	return { { to = "provider:chat", msg = msg } }
end

return mod<<State>> {
	title = "Chats",
	region = "settings",
	order = 0,
	guarded = true,
	tab = { title = "Chats", icon = "history" },
	-- Told as the page shows, to count again what a limit would delete.
	subscribe = { "app/window" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	agents = {
		-- What it shows is there to point at; a click there asks the user.
		view = "ask",
		commands = {
			{ name = "set_menu_bar", about = "Show Simple in the macOS menu bar, to open a new chat window from any app, or take it away.", msg = "menu-bar", value = "on or off" },
			-- The shortcut asks: its keys no longer reach any other app.
			{ name = "set_new_chat_shortcut", about = "Set the shortcut that opens a new chat window from any app (macOS). Look again after: `shortcut_state` says if another app has it, `problem` why it was refused.", msg = "shortcut", value = "two modifiers of ctrl, alt, shift and cmd with a key, such as ctrl-alt-n, or a function key such as f6; or off", asks = true },
			{ name = "delete_old_chats", about = "Pick when chats are deleted, counted from the last message in each: the old ones go at once, for good.", msg = "days", value = "30, 90 or 365 days, or never", asks = true },
			{ name = "always_keep_favorites", about = "Whether favorites stay however old they are.", msg = "keep-favorites", value = "on or off", asks = true },
			{ name = "always_keep_chats_in_folders", about = "Whether chats in folders stay however old they are.", msg = "keep-filed", value = "on or off", asks = true },
			{ name = "show_examples", about = "Show or hide example previews in new chats and on the Apps page.", msg = "examples", value = "on or off" },
			{ name = "repair_windows", about = "Whether a chat's window that breaks is repaired by itself.", msg = "mends", value = "on or off" },
		},
		tells = function(state: State, app)
			local chat = app.chat
			local keys = chat and chat.new_chat_keys
			local keep = chat and chat.history and chat.history.keep
			return {
				available = app.window.platform == "macos",
				menu_bar = chat ~= nil and chat.menu_bar == true,
				new_chat_shortcut = keys or "off",
				shortcut_state = keys and app.hotkeys and app.hotkeys[keys],
				problem = state.problem,
				delete_after_days = if keep and keep.days ~= 0 then keep.days else "never",
				keep_favorites = keep == nil or keep.favorites,
				keep_chats_in_folders = keep == nil or keep.filed,
				examples = chat ~= nil and chat.examples ~= nil and not chat.examples.hidden,
				repair_windows = chat ~= nil and chat.mends == true,
			}
		end,
		question = function(_, _, command: string, value: string?): string?
			if command == "set_new_chat_shortcut" then
				return if value == "off" then "Take away the shortcut that opens a new chat?" elseif value then `Open a new chat with “{value}” in every app? Other apps no longer get those keys.` else nil
			elseif command == "delete_old_chats" then
				local age = AGES[value or ""]
				return if age then `Delete chats {age} after their last message, starting now?` elseif value == "never" then "Stop deleting old chats?" else nil
			end
			local what = if command == "always_keep_favorites" then "favorites" else "chats in folders"
			return if value == "on" then `Always keep {what}, however old?` elseif value == "off" then `Let {what} be deleted when old, like other chats?` else nil
		end,
	},

	init = function()
		return { recording = false, problem = nil }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state, nil
		elseif msg.topic == "app/window" then
			return state, { { to = PAGE, msg = "look" } }
		elseif msg.menu_bar ~= nil then
			state.problem = nil
			return state, ask { menu_bar = msg.menu_bar == true }
		elseif msg.msg == "menu-bar" and (msg.value == "on" or msg.value == "off") then
			state.problem = nil
			return state, ask { menu_bar = msg.value == "on" }
		elseif msg.msg == "menu-bar" then
			state.problem = "The menu bar item is on or off."
		elseif msg.msg == "shortcut" then
			state.problem = nil
			return state, ask { new_chat_keys = if msg.value == "off" then false else msg.value }
		elseif msg.keys_field then
			state.recording = msg.keys_field == "record"
			if msg.keys_field == "set" or msg.keys_field == "clear" then
				state.problem = nil
				return state, ask { new_chat_keys = msg.keys or false }
			end
		elseif msg.reply == "quick-chat" and not msg.ok then
			state.problem = msg.error or "The setting could not be changed."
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

	view = function(state, app)
		local chat: any = app.chat
		local history = chat and chat.history
		local keys = chat and chat.new_chat_keys or nil
		local quick = if app.window.platform == "macos" then {
			available = chat ~= nil,
			on = chat ~= nil and chat.menu_bar == true,
			keys = keys,
			taken = keys ~= nil and app.hotkeys ~= nil and app.hotkeys[keys] == "taken",
			recording = state.recording,
		} else nil
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			gap = "none",
			chat_settings {
				id = "page",
				quick = quick,
				problem = state.problem,
				keep = history and history.keep,
				examples = chat and chat.examples,
				mends = chat and chat.mends,
			},
		}
	end,
}
