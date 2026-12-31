-- The two ways into an app, side by side: start one, or improve one there is.
-- An instance, as only one of those can go in a chat's `above`.

type Props = { id: string?, width: number, to: string }

local GAP = 12

local function door(icon: string, title: string, about: string, msg: any, to: string, width: number): Element
	return ui.row {
		class = "app-door",
		width = width,
		shrink = false,
		align = "center",
		msg = msg,
		to = to,
		accessibility_label = title,
		ui.row { class = "app-door-icon", width = 34, height = 34, shrink = false, align = "center", justify = "center", ui.icon { name = icon :: any, tone = "accent" } },
		ui.column {
			grow = true,
			gap = "none",
			ui.text { title, weight = "semibold", truncate = true },
			ui.text { about, size = "small", tone = "muted", truncate = true },
		},
	}
end

return component {
	title = "App Doors",
	category = "Simple",
	icon = "blocks",
	description = "Two cards side by side: start a new app, or improve one. They send `{ apps = \"new\" }` and `{ apps = \"improve\" }`.",
	when = "On Simple's Apps page, and over the message box of a new chat with room for them.",
	props = {
		["id"] = "its own, where it is drawn",
		["width"] = "what both have to fill, in pixels",
		["to"] = "who hears them: `parent`, what draws it, or `shell`",
	},
	styles = {
		[".app-door"] = { background = "card", border = "all", border_color = "border", radius = 10, padding = { 12, 14 }, gap = 12 },
		[".app-door:hover"] = { background = "list-hover", border_color = "accent" },
		[".app-door-icon"] = { background = "accent/12", radius = 8 },
	},
	example = { width = 560, to = "parent" },

	init = function(previous: any)
		return previous or {}
	end,

	update = function()
		return nil
	end,

	build = function(props: Props)
		local each = math.floor((props.width - GAP) / 2)
		return ui.row {
			shrink = false,
			style = { gap = GAP },
			door("layout-template", "Start a new app", "Prompts for boards, planners, maps…", { apps = "new" }, props.to, each),
			door("wand-sparkles", "Improve an app", "Ideas for one you already made", { apps = "improve" }, props.to, each),
		}
	end,
}
