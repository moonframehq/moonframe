-- Shows one chat's window, the mod its agent wrote, and asks once for the
-- room it needs: a chat opens small, and a map or an editor needs more.

-- `panes` are the other views its file draws that show here too, beside it
-- (components/window-places); `main` is false while its own is elsewhere.
type Props = { id: string?, mod: string, change_chat: string?, width: number, height: number, small: boolean?, main: boolean?, panes: { { key: string, title: string, min: number } }? }

local change_this = use "change-this"
local icon_button = use "icon-button"

return component {
	title = "Window Frame",
	category = "Simple",
	icon = "picture-in-picture-2",
	description = "One chat's window beside the chat; the app's window grows as it first shows.",
	when = "Simple's shell only.",
	props = {
		["mod"] = "the mod to show",
		["change_chat"] = "the chat that owns an editable window",
		["width"] = "how wide the app's window grows, at least",
		["height"] = "how high it grows, at least",
		["small"] = "leave the app's window the size it is",
		["main"] = "false while the window's own view shows elsewhere",
		["panes"] = "its panes that show here: { key, title, min }",
	},
	example = { id = "example", mod = "chat", width = 1180, height = 760, small = true },

	init = function(previous: any, props: Props)
		-- Once: the app's window reopens as large as it was, and keeps the
		-- size the user gives it. The shell gives another `id` to ask again.
		if previous then
			return previous
		end
		local state = { asked = true }
		if props.small then
			return state
		end
		return state, { { to = "app:grow", msg = { width = props.width, height = props.height } } }
	end,

	update = function(state)
		return state
	end,

	build = function(props: Props, _: any, app: any)
		-- An instance, so its `init` runs as it is shown, not at launch.
		local main: any = nil
		if props.main ~= false then
			local config = app and app.config
			local versions = app and app.chat and app.chat.versions
			local version = versions and versions[props.mod]
			main = if props.change_chat and (not config or config.change_this ~= false) and string.match(props.mod, "^window%-%d+$")
				then change_this { id = `edit-{props.change_chat}`, mod = props.mod, chat = props.change_chat, revision = version and version.current }
				else ui.mount { props.mod, id = "shown", props = { shown = true } }
		end
		local parts: { any } = {}
		if main then
			table.insert(parts, ui.pane { class = "window-part", min = 200, gap = "none", main })
		end
		local shown: { { key: string, title: string, min: number } } = props.panes or {}
		for _, pane in shown do
			local id = string.sub(pane.key, 6)
			table.insert(parts, ui.pane {
				class = "window-part",
				size = pane.min,
				min = 200,
				gap = "none",
				ui.row {
					class = "pane-bar",
					height = 34,
					shrink = false,
					align = "center",
					ui.text { pane.title, size = "small", tone = "muted", truncate = true },
					ui.spacer(),
					icon_button { icon = "picture-in-picture-2", size = "small", tooltip = "Open in a window of its own", to = "parent", msg = { place = pane.key, at = "window" } },
					icon_button { icon = "x", size = "small", tooltip = "Hide", to = "parent", msg = { place = pane.key, at = "hidden" } },
				},
				ui.mount { props.mod, id = pane.key, props = { pane = id } },
			})
		end
		if main and #parts == 1 then
			return ui.column { grow = true, gap = "none", main }
		end
		-- By what it holds, so each arrangement keeps the widths it was given.
		return ui.hsplit { id = `panes-{#parts}`, table.unpack(parts) }
	end,
}
