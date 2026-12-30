-- What an agent is told of Simple beside its chats and apps: the user's
-- folders, the tools it is connected to, and of the chat shown its window's
-- versions and the models and efforts it may be given. The shell adds it to
-- the rest; this draws nothing.

type Props = {
	-- The shell's `app`; without it, as in a preview, it draws an empty row.
	app: any,
	-- The chat shown: its record, and what is kept of its window.
	live: any?,
	versions: any?,
}

local function servers_of(mcp: any): any
	local servers: { any } = {}
	for _, server in mcp.servers or {} do
		table.insert(servers, { name = server.name, state = server.state, tools = server.tools })
	end
	local presets: { any } = {}
	for _, preset in mcp.presets or {} do
		if not preset.added then
			-- One that takes the user's own app is theirs to add, in Settings.
			table.insert(presets, { id = preset.id, name = preset.name, user_adds_in_settings = if preset.own_app then true else nil })
		end
	end
	return { servers = servers, presets = presets }
end

return component {
	title = "Simple Told",
	category = "Simple",
	icon = "info",
	description = "What an agent is told of Simple's folders, tools and the chat shown; it draws nothing.",
	when = "Simple's shell only.",
	props = {
		["app"] = "the shell's `app`",
		["live"] = "the record of the chat shown",
		["versions"] = "what is kept of its window",
	},
	example = {},

	build = function(props: Props): any
		local app, live = props.app, props.live
		if not app then
			return ui.row {}
		end
		local told: { [string]: any } = { versions = props.versions and props.versions.list }
		local folders: { any } = {}
		for _, folder in (app.chat and app.chat.history and app.chat.history.folders) or {} do
			table.insert(folders, { id = folder.id, name = folder.name })
		end
		told.folders = folders
		if app.mcp and app.mcp.available then
			told.mcp = servers_of(app.mcp)
		end
		for _, name in { "model", "effort" } do
			local control = live and live.view and live.view[name]
			if control then
				local choices: { any } = {}
				for _, choice in control.choices or {} do
					table.insert(choices, { id = choice.id, name = choice.name })
				end
				told[name] = { current = control.current, choices = choices }
			end
		end
		return told
	end,
}
