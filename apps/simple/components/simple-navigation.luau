-- Which navigation shows on the left of Simple, and which there are. It
-- returns data and draws nothing: components/simple-frame draws the one picked.
--
--   icons      the activity bar (components/app-rail), Simple's own
--   none       nothing
--   <mod>      a package's mod of the region `navigation`
--   window-3   the one a chat's agent wrote for its window, once the user
--              agreed to have it everywhere
--
-- A chat's window says which goes with it in its `tab.props.navigation`: one of
-- those, or `own`, which it draws itself as `props.navigation` is true. That
-- counts only while the chat, or the app it is, shows, and not once the user
-- went back to their usual one there (`usual`). Theirs is `app.chat.interface`
-- (crates/moonframe-chat/src/interface.rs), picked in Settings. One that is
-- not there gives way to the next, and at last to the icons.

type Style = { id: string, title: string, about: string? }
type Props = {
	-- The shell's `app`; without it, as in a preview, it draws an empty row.
	app: any,
	-- The mod of the window or app that shows.
	mod: string?,
	-- The mods for which the user went back to their usual one.
	usual: { [string]: boolean }?,
	-- Changes that for `mod`, and returns nothing.
	toggle: boolean?,
}

local RAIL = 48 -- how wide components/app-rail is
local WIDTH, LEAST, MOST = 240, 48, 400

local STYLES: { Style } = {
	{ id = "icons", title = "Icons", about = "Your apps as icons." },
	{ id = "none", title = "None", about = "Nothing on the left." },
}

local function props_of(kind: any): any
	return if kind and type(kind.props) == "table" then kind.props else {}
end

return component {
	title = "Simple Navigation",
	category = "Simple",
	icon = "panel-left",
	description = "Which navigation Simple shows on the left: the user's, or the one that goes with the chat shown.",
	when = "Simple's shell and its page of Settings only.",
	props = {
		["app"] = "the caller's `app`",
		["mod"] = "the mod of the window or app that shows, which may ask for one",
		["usual"] = "the mods for which the user went back to their usual one",
		["toggle"] = "changes `usual` for `mod` instead",
	},
	example = {},

	build = function(props: Props): any
		if props.toggle then
			if props.mod and props.usual then
				props.usual[props.mod] = not props.usual[props.mod] or nil
			end
			return ui.row {}
		end
		local app = props.app
		if not app then
			return ui.row {}
		end
		local kinds: { [string]: any } = {}
		for _, kind in app.kinds or {} do
			local name = string.match(kind.kind, "^mod:(.+)$")
			if name then
				kinds[name] = kind
			end
		end
		local mods = app.mods or {}
		local styles: { Style } = table.clone(STYLES)
		local plugins = (app.regions and app.regions.navigation) or {}
		for _, name in plugins do
			local kind = kinds[name]
			table.insert(styles, { id = name, title = if kind then kind.title else name, about = props_of(kind).about })
		end

		-- What draws the style `id`, or nil when it is not there.
		local function found(id: any): any
			if id == "icons" then
				return { id = id, width = RAIL }
			elseif id == "none" then
				return { id = id, width = 0 }
			elseif type(id) ~= "string" or not table.find(mods, id) then
				return nil
			end
			local own = props_of(kinds[id])
			if table.find(plugins, id) then
				return { id = id, mod = id, width = math.clamp(tonumber(own.width) or WIDTH, LEAST, MOST) }
			elseif string.match(id, "^window%-%d+$") and own.navigation == "own" then
				return { id = id, mod = id, own = true, width = math.clamp(tonumber(own.navigation_width) or WIDTH, LEAST, MOST) }
			end
			return nil
		end

		local picked = app.chat and app.chat.interface and app.chat.interface.navigation
		local usual = found(picked) or found "icons"
		if usual.own then
			local kind = kinds[usual.id]
			table.insert(styles, { id = usual.id, title = if kind then kind.title else usual.id, about = "Made in one of your chats." })
		end

		local mod = props.mod
		local wanted = if mod then props_of(kinds[mod]).navigation else nil
		local asked: any = nil
		if wanted == "own" then
			asked = found(mod)
		elseif wanted ~= nil and not (type(wanted) == "string" and string.match(wanted, "^window%-")) then
			-- Another chat's is not its to bring.
			asked = found(wanted)
		end
		if asked and asked.id == usual.id then
			asked = nil
		end
		local back = asked ~= nil and mod ~= nil and props.usual ~= nil and props.usual[mod] == true
		return {
			shown = if asked and not back then asked else usual,
			usual = usual.id,
			-- The chat brings another than the user's: whether it shows.
			brought = if asked then not back else nil,
			styles = styles,
		}
	end,
}
