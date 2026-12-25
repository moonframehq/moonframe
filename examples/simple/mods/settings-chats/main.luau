-- Settings, Chats: how long chats are kept, whether the examples show,
-- and Simple's item in the menu bar. The `chat` provider takes only those from it, so it is `guarded`.

local chat_settings = use "chat-settings"

return mod {
	title = "Chats",
	region = "settings",
	order = 3,
	guarded = true,
	tab = { title = "Chats", icon = "history" },
	-- Told as the page shows, to count again what a limit would delete.
	subscribe = { "app/window" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "app/window" then
			return state, { { to = "chat-settings#page", msg = "look" } }
		end
		return state, nil
	end,

	view = function(_, app)
		local history = app.chat and app.chat.history
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			chat_settings { id = "page", keep = history and history.keep, examples = app.chat and app.chat.examples, menu_bar = if app.chat and app.window.platform == "macos" then app.chat.menu_bar == true else nil },
		}
	end,
}
