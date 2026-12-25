-- Which computer a chat's agent runs on: before the first prompt, a menu of
-- this one and those `app.chat.hosts` lists; after it, the other's name. It
-- draws nothing while there is only this computer.

type Props = {
	hosts: { any }?,
	picked: string?,
	host: any,
	chat: any,
	open: boolean?,
	toggle: any,
	event: string?,
	plain: boolean?,
	to: string?,
}

local chat_tools = use "chat-tools"
local dropdown = use "dropdown"

-- What a menu says beside a computer it was asked about.
local function detail(host: any): string?
	if host.state == "failed" then
		return "Can't be used now"
	elseif host.state == "ready" and #(host.agents or {}) == 0 then
		return "No agent there"
	end
	return nil
end

return component {
	title = "Chat Machine",
	category = "Data",
	icon = "monitor",
	description = "Which computer a chat's agent runs on: a menu of this one and the user's others before the first prompt, then the other's name; nothing where there is only this one.",
	when = "In a composer of your own that starts chats on the `chat` provider; `agent-chat` draws it with `machines = true`.",
	props = {
		["hosts"] = "`app.chat.hosts`",
		["picked"] = "the id of the one a new chat starts on; nil for this computer",
		["host"] = "of a chat already started, its `host` in `app.chat.chats`: its name shows, and no menu",
		["chat"] = "that chat: its name then opens what of this computer its agent may use (`chat-tools`)",
		["open"] = "the menu shows",
		["toggle"] = "message that opens and closes it",
		["event"] = "key of the message a pick sends, default \"machine\": { machine = id }, with \"\" for this computer",
		["plain"] = "only small text, for a line of settings under a field",
		["to"] = "mod to send messages to, if not the drawing one",
	},
	styles = {
		[".chat-machine"] = { padding = { 2, 5 }, color = "muted-foreground" },
	},
	example = {
		hosts = { { id = "studio", name = "Studio", state = "ready", agents = { "claude" } }, { id = "vm", name = "Build VM", state = "failed", error = "Build VM can't be reached.", agents = {} } },
		picked = "studio",
	},

	build = function(props: Props)
		local chat = props.chat
		if chat and props.host and props.host.tools then
			return chat_tools {
				id = `tools-{chat.id}`,
				chat = chat.id,
				host = props.host,
				working = chat.view ~= nil and chat.view.status == "working",
				to = props.to,
			}
		end
		if props.host then
			return ui.row {
				class = "chat-machine",
				align = "center",
				gap = "small",
				tooltip = `The agent runs on {props.host.name}`,
				ui.icon { name = "monitor", size = "small" },
				ui.text { props.host.name, size = "small", truncate = true },
			}
		end
		local hosts = props.hosts or {}
		if #hosts == 0 then
			return nil
		end
		local options: { any } = { { id = "", label = "This computer", icon = "laptop" } }
		for _, host in hosts do
			table.insert(options, { id = host.id, label = host.name, icon = "monitor", detail = detail(host) })
		end
		return dropdown {
			icon = "monitor",
			selected = props.picked or "",
			options = options,
			open = props.open == true,
			toggle = props.toggle,
			dismiss = props.toggle,
			event = props.event or "machine",
			plain = props.plain,
			side = "top",
			width = 260,
			max_height = 320,
			to = props.to,
		}
	end,
}
