-- What packages and agents show around a chat: a package's sidebar on its
-- left, and the panel of tabs on its right. Always the same split, so the chat
-- stays where it is as they come and go.

local side_panel = use "side-panel"

type Props = {
	main: any,
	lights: any,
	toggle: any,
	sidebar: boolean,
	panel: boolean,
	sizes: { sidebar: number, panel: number },
	kinds: { any }?,
	plugins: { string }?,
	chat: string?,
	blank: boolean?,
	mod: string?,
	listed: any,
}

return component {
	title = "Simple Panes",
	category = "Simple",
	icon = "columns-3",
	description = "A chat with a package's sidebar on its left and the panel of tabs on its right.",
	when = "Simple's shell only: it hears `{ panel = false }`.",
	props = {
		["main"] = "the chat, its window and the bar over them",
		["lights"] = "the room for the window's own buttons, over the sidebar",
		["toggle"] = "the button that hides the sidebar",
		["sidebar"] = "the sidebar shows",
		["panel"] = "the panel shows",
		["sizes"] = "how wide each starts",
		["kinds"] = "the shell's `app.kinds`, for the plugins' titles",
		["plugins"] = "the mods packages add to the region `right`",
		["chat"] = "the `app.chat` chat shown, once started",
		["blank"] = "it has an empty tab in the panel",
		["mod"] = "the window whose agent may list tabs",
		["listed"] = "the tabs it lists",
	},
	example = { main = ui.text "The chat", sidebar = false, panel = false, sizes = { sidebar = 240, panel = 320 } },

	build = function(props: Props)
		local sizes = props.sizes
		local plugins = props.plugins or {}
		local titles: { [string]: string } = {}
		for _, kind in props.kinds or {} do
			local name = string.match(kind.kind, "^mod:(.+)$")
			if name and table.find(plugins, name) then
				titles[name] = kind.title
			end
		end
		return ui.hsplit {
			id = "sidebar",
			ui.pane {
				class = "simple-sidebar",
				size = sizes.sidebar,
				reset = sizes.sidebar,
				min = 180,
				max = 360,
				fixed = true,
				visible = props.sidebar,
				lazy = true,
				gap = "none",
				ui.row { class = "simple-bar", drag = true, height = 40, shrink = false, align = "center", props.lights, ui.spacer(), props.toggle },
				ui.region { name = "sidebar" },
			},
			ui.pane { min = 280, gap = "none", props.main },
			ui.pane {
				class = "simple-panel",
				size = sizes.panel,
				reset = sizes.panel,
				min = 240,
				max = 640,
				fixed = true,
				visible = props.panel,
				lazy = true,
				gap = "none",
				side_panel {
					id = "side",
					plugins = plugins,
					titles = titles,
					chat = props.chat,
					blank = props.blank,
					mod = props.mod,
					listed = props.listed,
					hide = { panel = false },
				},
			},
		}
	end,
}
