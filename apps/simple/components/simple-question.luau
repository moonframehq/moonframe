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
	if command == "delete_chat" then
		for _, one in look.all_chats(state, app) do
			if `{one.window}:{one.chat}` == value then
				return `Delete the chat “{look.title_of(look.record(app, one.chat), one)}”?`, "Delete"
			end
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
