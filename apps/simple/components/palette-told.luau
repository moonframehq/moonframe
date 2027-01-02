-- What `simple-palette` reads of the shell's `app`. As a prop, the whole of it
-- would copy every chat for each word an agent writes, and past 10,000 values
-- would not draw. This draws nothing.

type Props = { app: any }

return component {
	title = "Palette Told",
	category = "Simple",
	icon = "info",
	description = "What the command palette reads of the shell's `app`, without what the chats say; it draws nothing.",
	when = "Simple's shell only, for `simple-palette`.",
	props = {
		["app"] = "the shell's `app`",
	},
	example = {},

	build = function(props: Props): any
		local app = props.app
		if not app then
			return ui.row {}
		end
		local told: { [string]: any } = { mods = app.mods, kinds = app.kinds, window = app.window }
		local service = app.chat
		if not service then
			return told
		end
		local chats: { any } = {}
		for _, chat in service.chats or {} do
			local view = chat.view
			table.insert(chats, {
				id = chat.id, owner = chat.owner, cwd = chat.cwd, waiting = chat.waiting, name = chat.name,
				view = view and { title = view.title, status = view.status, permissions = view.permissions },
			})
		end
		local agent = service.preferred_agent or service.default or "claude"
		local offered = service.controls and service.controls[agent]
		told.chat = {
			available = service.available, default = agent, saved = service.saved, chats = chats,
			controls = offered and { [agent] = { name = offered.name } },
		}
		return told
	end,
}
