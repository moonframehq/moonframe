-- What the user is asked before an agent does one of the commands that ask
-- (`asks` in components/simple-commands). It returns the question as `text`,
-- none for what is no longer there, and as `yes` what the button that agrees
-- says, and draws nothing.

local chat_lookup = use "chat-lookup"
local look: any = chat_lookup {}

type Props = {
	command: string?,
	value: string?,
	-- The shell's `app` and `state`.
	app: any,
	state: any,
}

-- The choice `id` of a chat's model or effort, by its name.
local function named(live: any, setting: string, id: string): string
	local control = live and live.view and live.view[setting]
	for _, choice in (control and control.choices) or {} do
		if choice.id == id then
			return choice.name or id
		end
	end
	return id
end

local function question(props: Props): (string?, string?)
	local app, state = props.app, props.state
	local command, value = props.command, props.value or ""
	if command == "add_mcp_server" then
		local target = value
		for _, preset in (app.mcp and app.mcp.presets) or {} do
			if preset.id == value then
				target = `{preset.name} ({preset.target})`
			end
		end
		return `Add the MCP server {target} for every chat?`, "Add"
	end
	local id, choice = string.match(value, "^(%S+)%s*(.*)$")
	for _, one in look.all_chats(state, app) do
		if `{one.window}:{one.chat}` ~= id then
			continue
		end
		local live = look.record(app, one.chat)
		local title = look.title_of(live, one)
		if command == "delete_chat" then
			return `Delete the chat “{title}”?`, "Delete"
		elseif not choice or choice == "" then
			return nil, nil
		elseif command == "set_model" then
			return `Switch “{title}” to {named(live, "model", choice)}? It may cost more.`, "Switch"
		elseif command == "set_effort" then
			return `Change the effort of “{title}” to {named(live, "effort", choice)}? It may cost more.`, "Change"
		end
	end
	return nil, nil
end

return component {
	title = "Simple Question",
	category = "Simple",
	icon = "circle-help",
	description = "What the user is asked before a chat's agent runs a command that asks.",
	when = "Simple's shell only.",
	props = {
		["command"] = "the command's `name`; without it, as in a preview, it draws an empty row",
		["value"] = "what the agent ran it with",
		["app"] = "the shell's `app`",
		["state"] = "the shell's state",
	},
	example = {},

	build = function(props: Props): any
		if not props.command then
			return ui.row {}
		end
		local text, yes = question(props)
		return { text = text, yes = yes }
	end,
}
