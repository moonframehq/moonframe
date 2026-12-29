-- What the user is asked before an agent does one of the commands that ask
-- (`asks` in components/simple-commands). It returns the question as `text`,
-- none for what is no longer there, and draws nothing.

type Props = {
	command: string?,
	value: string?,
	-- The MCP servers there are to add, each `{ id, name, target }`.
	presets: { any }?,
	-- The versions of the shown chat's window, each `{ id, title }`.
	versions: { any }?,
	-- The window `value` names, if there is one.
	kind: any,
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
		return `Add the MCP server {target} for every chat, here and in Sheprd?`
	end
	if command == "use_version" then
		for _, version in props.versions or {} do
			if version.id == value then
				return `Go back to “{version.title}”?`
			end
		end
		return nil
	end
	if command == "keep_app" or command == "remove_app" then
		local name = if props.kind then props.kind.title else value
		return if command == "keep_app" then `Keep “{name}” in the activity bar?` else `Take “{name}” off the activity bar?`
	end
	if command == "set_navigation" then
		local name = if props.kind then props.kind.title else value
		return `Show the navigation “{name}” on the left in every chat?`
	end
	if command == "set_layout" then
		local name = if props.kind then props.kind.title elseif value == "single" then "One Chat" else value
		return `Show the chats you have open as “{name}” everywhere?`
	end
	local id, choice = string.match(value, "^(%S+)%s*(.*)$")
	local title = id and props.titles and props.titles[id]
	if not title then
		return nil
	end
	if command == "delete_chat" then
		return `Delete the chat “{title}”?`
	elseif command == "set_model" then
		return `Switch the chat “{title}” to the model “{choice}”?`
	elseif command == "set_effort" then
		return `Set how hard the model of “{title}” thinks to “{choice}”?`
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
		["versions"] = "the versions of the shown chat's window",
		["kind"] = "the window `value` names, if there is one",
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
