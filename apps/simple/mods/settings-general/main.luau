-- Settings, General: a new chat from any app, from the macOS menu bar or by a
-- shortcut. The `chat` provider keeps both, for every window of the app, and
-- takes them from it (`keepers`), so it is `guarded`. Under them, the skill for
-- agents outside Simple (components/skill-setting).

local settings_row = use "settings-row"
local shortcut_field = use "shortcut-field"
local skill_setting = use "skill-setting"
local switch = use "switch"

type State = { recording: boolean, problem: string? }

local function ask(msg: any): { any }
	msg.id = "general"
	return { { to = "provider:chat", msg = msg } }
end

return mod<<State>> {
	title = "General",
	region = "settings",
	order = 0,
	guarded = true,
	tab = { title = "General", icon = "settings" },
	styles = { [".settings-body"] = { padding = { 20, 24 } } },

	agents = {
		-- The shortcut asks: its keys no longer reach any other app.
		commands = {
			{ name = "set_menu_bar", about = "Show Simple in the macOS menu bar, to open a new chat window from any app, or take it away.", msg = "menu-bar", value = "on or off" },
			{ name = "set_new_chat_shortcut", about = "Set the shortcut that opens a new chat window from any app (macOS). Look again after: `shortcut_state` says if another app has it, `problem` why it was refused.", msg = "shortcut", value = "two modifiers of ctrl, alt, shift and cmd with a key, such as ctrl-alt-n, or a function key such as f6; or off", asks = true },
		},
		tells = function(state: State, app)
			local keys = app.chat and app.chat.new_chat_keys
			return {
				available = app.window.platform == "macos",
				menu_bar = app.chat ~= nil and app.chat.menu_bar == true,
				new_chat_shortcut = keys or "off",
				shortcut_state = keys and app.hotkeys and app.hotkeys[keys],
				problem = state.problem,
			}
		end,
		question = function(_, _, _, value: string?): string?
			return if value == "off" then "Take away the shortcut that opens a new chat?" elseif value then `Open a new chat with “{value}” in every app? Other apps no longer get those keys.` else nil
		end,
	},

	init = function()
		return { recording = false, problem = nil }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state, nil
		elseif msg.menu_bar ~= nil then
			state.problem = nil
			return state, ask { menu_bar = msg.menu_bar == true }
		elseif msg.msg == "menu-bar" and (msg.value == "on" or msg.value == "off") then
			state.problem = nil
			return state, ask { menu_bar = msg.value == "on" }
		elseif msg.msg == "shortcut" then
			state.problem = nil
			return state, ask { new_chat_keys = if msg.value == "off" then false else msg.value }
		elseif msg.msg == "menu-bar" then
			state.problem = "The menu bar item is on or off."
		elseif msg.keys_field then
			state.recording = msg.keys_field == "record"
			if msg.keys_field == "set" or msg.keys_field == "clear" then
				state.problem = nil
				return state, ask { new_chat_keys = msg.keys or false }
			end
		elseif msg.reply == "general" and not msg.ok then
			state.problem = msg.error or "The setting could not be changed."
		end
		return state, nil
	end,

	view = function(state, app)
		local chat: any = app.chat
		local keys = chat and chat.new_chat_keys or nil
		local on = chat ~= nil and chat.menu_bar == true
		local taken = keys and app.hotkeys and app.hotkeys[keys] == "taken"
		local skill = app.agent_skill and app.agent_skill.available and skill_setting { id = "skill", skill = app.agent_skill }
		if app.window.platform ~= "macos" then
			return ui.column {
				class = "settings-body",
				grow = true,
				scroll = true,
				skill,
				ui.text { "Opening a chat from other apps works on macOS only, for now.", tone = "muted", wrap = true },
			}
		end
		return ui.column {
			class = "settings-body",
			grow = true,
			scroll = true,
			gap = "none",
			settings_row {
				title = "Show in menu bar",
				description = "Open a new chat window from any app.",
				switch { on = on, disabled = chat == nil, msg = { menu_bar = not on } },
			},
			settings_row {
				title = "New chat shortcut",
				description = "Opens a new chat window from any app, while Simple is open.",
				border = skill ~= nil and skill ~= false,
				shortcut_field { id = "new-chat-keys", event = "keys_field", value = keys, recording = state.recording, clearable = true, width = 180 },
			},
			taken and ui.text { "Another app has this shortcut. Pick another one.", size = "small", tone = "warning", wrap = true },
			state.problem and ui.text { state.problem, size = "small", tone = "warning", wrap = true },
			skill,
		}
	end,
}
