-- What packages and agents show around a chat: a package's sidebar on its
-- left, and the panel of tabs on its right, under the bar. Always the same split, so the chat
-- stays where it is as they come and go.

local side_panel = use "side-panel"

type Props = {
	progress: any?,
	-- The frame has the bar, over the sidebar too.
	framed: boolean?,
	bar: any,
	main: any,
	lights: any,
	toggle: any,
	sidebar: boolean,
	panel: boolean,
	sizes: { sidebar: number, panel: number },
	panel_width: number?,
	sidebar_width: number?,
	kinds: { any }?,
	plugins: { string }?,
	chat: string?,
	blank: boolean?,
	mod: string?,
	listed: any,
	-- Where each of the chat's views shows (components/window-places).
	views: { any }?,
	agents: { n: number, job: string?, pick: (string | boolean)? }?,
	front: { n: number, mod: string }?,
}

return component {
	title = "Simple Panes",
	category = "Simple",
	icon = "columns-3",
	description = "A chat with a package's sidebar on its left and the panel of tabs on its right.",
	when = "Simple's shell only: it hears `resized` as the panel is dragged wider, `sidebar_resized` as the sidebar is.",
	props = {
		["progress"] = "the current chat’s progress and outstanding questions",
		["bar"] = "what is over the chat, its window and the panel",
		["framed"] = "the frame draws the bar instead (components/simple-frame)",
		["main"] = "the chat and its window",
		["lights"] = "the room for the window's own buttons, over the sidebar",
		["toggle"] = "the button that hides the sidebar",
		["sidebar"] = "the sidebar shows",
		["panel"] = "the panel shows",
		["sizes"] = "how wide each starts",
		["panel_width"] = "how wide the user dragged the panel",
		["sidebar_width"] = "how wide they dragged the sidebar",
		["kinds"] = "the shell's `app.kinds`, for the plugins' titles",
		["plugins"] = "the mods packages add to the region `right`",
		["chat"] = "the `app.chat` chat shown, once started",
		["blank"] = "it has an empty tab in the panel",
		["mod"] = "the window whose agent may list tabs",
		["listed"] = "the tabs it lists",
		["agents"] = "its sub-agents have a tab: what of them was last asked for, { n, pick }",
		["front"] = "the plugin whose tab was last asked for, { n, mod }",
		["views"] = "where each of its views shows: { id, title, at }",
	},
	example = { main = ui.text "The chat", sidebar = false, panel = false, sizes = { sidebar = 240, panel = 320 } },

	build = function(props: Props)
		local sizes = props.sizes
		local width = props.panel_width or sizes.panel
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
			resize = "sidebar_resized",
			ui.pane {
				class = "simple-sidebar",
				size = props.sidebar_width or sizes.sidebar,
				reset = sizes.sidebar,
				min = 180,
				max = 360,
				fixed = true,
				visible = props.sidebar,
				lazy = true,
				gap = "none",
				not props.framed and ui.row { class = "simple-bar", drag = true, height = 40, shrink = false, align = "center", props.lights, ui.spacer(), props.toggle },
				ui.region { name = "sidebar" },
			},
			ui.pane {
				min = 280,
				gap = "none",
				not props.framed and props.bar,
				ui.hsplit {
					id = "panel",
					resize = "resized",
					ui.pane { min = 280, gap = "none", props.main },
					ui.pane {
						class = "simple-panel",
						size = width,
						reset = sizes.panel,
						min = 240,
						max = 640,
						fixed = true,
						visible = props.panel,
						lazy = true,
						gap = "none",
						side_panel { id = "side", progress = props.progress, width = width, plugins = plugins, titles = titles, chat = props.chat, blank = props.blank, mod = props.mod, listed = props.listed, views = props.views, agents = props.agents, wanted = props.front },
					},
				},
			},
		}
	end,
}
