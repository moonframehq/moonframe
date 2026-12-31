-- What the user is asked before an agent does one of the commands that ask
-- (`asks` in components/simple-commands). It returns the question as `text`,
-- none for what is no longer there, and draws nothing.

type Props = {
	command: string?,
	value: string?,
	-- The MCP servers there are to add, each `{ id, name, target }`.
	presets: { any }?,
	-- Every chat's title, by the `id` an agent is told it by.
	titles: { [string]: string }?,
}

local function question(props: Props): string?
	local command, value = props.command, props.value or ""
	if command == "add_mcp_server" then
		local target = value
		for _, preset in props.presets or {} do
			if preset.id == value then
				target = `{preset.name} ({preset.target})`
			end
		end
		return `Add the MCP server {target} for every chat?`
	end
	local title = props.titles and props.titles[value]
	if title and command == "delete_chat" then
		return `Delete the chat “{title}”?`
	end
	return nil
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
		["presets"] = "the MCP servers there are to add",
		["titles"] = "every chat's title, by the `id` an agent is told it by",
	},
	example = {},

	build = function(props: Props): any
		if not props.command then
			return ui.row {}
		end
		return { text = question(props) }
	end,
}
