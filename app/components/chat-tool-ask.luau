-- What an agent on another computer asks to use of this one, one call at a
-- time: which file or folder, by its real path, and the user's answer. The
-- app asks it, not the agent, whatever that agent's mode is.

type Props = {
	chat: any,
	to: string?,
}

local TITLES: { [string]: string } = {
	list_folder = "wants to see what is in a folder of this computer",
	look = "wants to see what this chat's window shows",
	read_file = "wants to read a file of this computer",
}

-- A plugin's tool is called `<plugin>__<tool>`.
local function title_of(ask: any): string
	local plugin, tool = string.match(ask.tool, "^(.-)__(.+)$")
	return if plugin then `wants to use {tool} of the plugin {plugin}` else (TITLES[ask.tool] or ask.tool)
end

return component {
	title = "Chat Tool Ask",
	category = "Data",
	icon = "shield",
	description = "A call an agent on another computer made of this one's tools (look at the chat's window, list or read a shared folder, a plugin's), with the real path or what the plugin is handed, and Allow, Always in this chat, or Don't allow; nothing while none waits.",
	when = "`agent-chat` draws it over the composer; elsewhere, for a chat of `app.chat` whose `host.tools.asks` has some.",
	props = {
		["chat"] = "the `app.chat` chat",
		["to"] = "mod to send the answer to, if not the chat provider",
	},
	styles = {
		[".chat-tool-ask"] = { border = true, border_color = "accent/50", background = "accent/6", radius = 12, padding = { 10, 12 }, gap = 8 },
		[".chat-tool-ask-icon"] = { color = "accent", padding = { 4, 0, 0, 0 } },
		[".chat-tool-ask-path"] = { font = "mono" },
	},
	example = {
		chat = {
			id = "a",
			host = { name = "Studio", tools = { on = true, asks = { { id = 1, tool = "read_file", path = "/Users/me/Taxes/2025/notes.txt" } } } },
		},
	},

	build = function(props: Props)
		local chat = props.chat
		local tools = chat and chat.host and chat.host.tools
		local ask = tools and tools.asks[1]
		if not ask then
			return nil
		end
		local to = props.to or "provider:chat"
		local function answer(with: string): any
			return { tools = chat.id, call = ask.id, answer = with }
		end
		local folders = ask.tool == "list_folder" and ask.path == nil
		local title = if folders then "wants to know which folders you share with it" else title_of(ask)
		return ui.column {
			class = "chat-tool-ask",
			shrink = false,
			ui.row {
				gap = "small",
				align = "start",
				ui.row { class = "chat-tool-ask-icon", ui.icon { name = "shield", size = "small" } },
				ui.column { grow = true, ui.text { `The agent on {chat.host.name} {title}`, weight = "medium", wrap = true } },
			},
			ask.path and ui.text { ask.path, size = "small", class = "chat-tool-ask-path", wrap = true },
			ask.words and ui.text { ask.words, size = "small", class = "chat-tool-ask-path", wrap = true },
			ui.text { `What it reads goes to {chat.host.name} and to the company that runs its model.`, size = "small", tone = "muted", wrap = true },
			ui.row {
				gap = "small",
				wrap = true,
				ui.button { "Allow", small = true, variant = "primary", msg = answer("once"), to = to },
				ui.button { "Always in this chat", small = true, variant = "outline", msg = answer("always"), to = to, tooltip = if ask.tool == "read_file" then "Any file in the folders you share with it" else nil },
				ui.button { "Don't allow", small = true, variant = "ghost", msg = answer("no"), to = to },
			},
			#tools.asks > 1 and ui.text { `{#tools.asks - 1} more after this`, size = "small", tone = "muted" },
		}
	end,
}
