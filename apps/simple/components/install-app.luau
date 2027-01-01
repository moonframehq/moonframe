-- "Install as App": puts a saved UI or an app of the activity bar in the
-- system's list of apps, with a name and an icon of its own (`app:launcher`).
-- Opening it there opens its window alone, without the chats. A small sheet:
-- the name and the tile's color show at once, the symbols after a click on
-- the icon.

local dialog = use "dialog"
local swatches = use "swatches"

type Installed = { mod: string, name: string, icon: string?, color: string? }

type Props = {
	mod: string,
	name: string,
	icon: string?,
	installed: Installed?,
}

type State = {
	name: string,
	icon: any,
	color: string,
	picture: string?,
	-- The one there has a picture, which a new name alone would lose.
	pictured: boolean,
	symbols: boolean,
	pending: boolean,
	problem: string?,
}

local COLORS = { "#2563eb", "#7c3aed", "#db2777", "#ea580c", "#16a34a", "#0d9488", "#475569" }
local SYMBOLS: { any } = {
	"app-window", "house", "star", "heart", "activity", "chart-column", "chart-line", "calendar",
	"clock", "list-checks", "notebook", "book-open", "map", "plane", "music", "camera",
	"image", "video", "wallet", "shopping-cart", "utensils", "dumbbell", "leaf", "flask-conical",
	"rocket", "code", "terminal", "database", "mail", "users", "gamepad-2", "lightbulb",
}
local ICON = 76
local MAX_NAME = 60
-- What its window opens at.
local SIZE = { width = 960, height = 680 }

local function trimmed(name: string): string
	return string.match(name, "^%s*(.-)%s*$") or ""
end

-- The first `MAX_NAME` characters of `name`, whole.
local function fitted(name: string): string
	local long = utf8.len(name)
	if not long or long <= MAX_NAME then
		return name
	end
	return string.sub(name, 1, (utf8.offset(name, MAX_NAME + 1) or 1) - 1)
end

return component {
	title = "Install App",
	category = "Simple",
	icon = "app-window",
	description = "A sheet that installs a saved UI, or an app of the activity bar, as an app of its own, with a name and an icon.",
	when = "Simple's Saved UIs and app bar only: the parent hears `{ install_done = mod }` once it is installed and `install-close` to leave it.",
	props = {
		["mod"] = "the saved UI's or app's id",
		["name"] = "the name it starts with",
		["icon"] = "the symbol it starts with",
		["installed"] = "the one there is, from `app:launcher`'s list, to change it",
	},
	styles = {
		[".install-app-name"] = { background = "background", border = "all", border_color = "border", radius = 7, padding = { 6, 10 } },
		[".install-app-icon:hover"] = { opacity = 0.85 },
		[".install-app-symbol"] = { radius = 7 },
		[".install-app-symbol:hover"] = { background = "list-hover" },
		[".install-app-symbol:selected"] = { background = "secondary" },
	},
	example = { id = "example", mod = "saved-1", name = "Race training", icon = "activity" },

	init = function(_: any, props: Props): State
		local there = props.installed
		return {
			name = fitted(if there then there.name else props.name),
			icon = (there and there.icon) or props.icon or SYMBOLS[1],
			color = (there and there.color) or COLORS[1],
			pictured = there ~= nil and there.icon == nil,
			symbols = false,
			pending = false,
		}
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local kind = if type(msg) == "table" then msg.msg else msg
		if type(msg) == "table" and msg.install_reply then
			state.pending = false
			if msg.ok then
				return state, { { to = "parent", msg = { install_done = props.mod } } }
			end
			state.problem = msg.error or "It could not be installed."
		elseif state.pending then
			return nil, nil
		elseif kind == "dismiss" then
			return state, { { to = "parent", msg = "install-close" } }
		elseif kind == "name" then
			state.name = msg.value or ""
		elseif kind == "symbols" then
			state.symbols = not state.symbols
		elseif kind == "picture" then
			return state, { { to = "app:pick", msg = { kind = "open", types = { "png", "jpg", "jpeg", "webp" }, prompt = "Use Picture", reply = { picked = true } } } }
		elseif kind == "install" then
			local name = trimmed(state.name)
			if name == "" or (state.pictured and not state.picture) then
				return nil, nil
			end
			state.pending, state.problem = true, nil
			local ask: any = {
				install = props.mod,
				id = "shown",
				props = { shown = true, alone = true },
				size = SIZE,
				name = fitted(name),
				reply = { install_reply = true },
			}
			if state.picture then
				ask.picture = state.picture
			else
				ask.icon, ask.color = state.icon, state.color
			end
			return state, { { to = "app:launcher", msg = ask } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.symbol then
			state.icon, state.picture, state.pictured, state.symbols = msg.symbol, nil, false, false
		elseif msg.color then
			state.color, state.picture, state.pictured = msg.color, nil, false
		elseif msg.picked then
			local path = msg.paths and msg.paths[1]
			if path then
				state.picture, state.pictured, state.symbols = path, false, false
			end
		else
			return nil, nil
		end
		return state, nil
	end,

	build = function(props: Props, state: State)
		local there = props.installed
		local shown: any = if state.pictured then "image" else state.icon
		local tile = ui.row {
			class = "install-app-icon",
			width = ICON,
			height = ICON,
			shrink = false,
			align = "center",
			justify = "center",
			tooltip = "Change the icon",
			accessibility_label = "Change the icon",
			msg = "symbols",
			style = { background = if state.picture then nil else state.color, radius = 17, color = "#ffffff" },
			if state.picture
				then ui.image { src = state.picture, width = ICON, height = ICON, fit = "cover", style = { radius = 17 } }
				else ui.icon { name = shown, style = { color = "#ffffff", size = 41 } },
		}
		local cells: { any } = {}
		for _, symbol in SYMBOLS do
			table.insert(cells, ui.row {
				class = "install-app-symbol",
				width = 36,
				height = 34,
				align = "center",
				justify = "center",
				selected = state.icon == symbol and not state.picture and not state.pictured,
				accessibility_label = symbol,
				msg = { symbol = symbol },
				ui.icon { name = symbol },
			})
		end
		return dialog {
			open = true,
			title = if there then `Change “{there.name}”` else "Install as App",
			dismiss = "dismiss",
			plain = true,
			hint = false,
			close = false,
			width = 380,
			buttons = {
				{ label = "Cancel", variant = "ghost", msg = "dismiss", disabled = state.pending },
				{
					label = if state.pending then "Installing…" elseif there then "Save" else "Install",
					variant = "primary",
					msg = "install",
					disabled = state.pending or trimmed(state.name) == "" or (state.pictured and not state.picture),
				},
			},
			ui.row {
				align = "center",
				style = { gap = 16 },
				tile,
				ui.column {
					grow = true,
					style = { gap = 10 },
					ui.input { id = "name", class = "install-app-name", grow = true, focus = true, value = state.name, placeholder = "Name", change = "name", submit = "install", keys = { escape = "dismiss" } },
					swatches { colors = COLORS, selected = if state.picture or state.pictured then nil else state.color, event = "color", size = 20 },
				},
			},
			state.symbols and ui.column {
				gap = "small",
				ui.row { gap = "none", wrap = true, table.unpack(cells) },
				ui.button { "Use a Picture…", icon = "image", small = true, variant = "ghost", msg = "picture" },
			},
			state.pictured and ui.text { "Pick its icon again to change it.", size = "small", tone = "muted" },
			state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
			ui.text { "Opens in its own window, from your apps menu. Changes you save to this UI show there too.", size = "small", tone = "muted", wrap = true },
		}
	end,
}
