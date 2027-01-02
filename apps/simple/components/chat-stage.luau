-- A chat, and its window where its `place` puts it. The chat is always the
-- same pane of the same splits, with room for the window on each side of it,
-- so the window slides in and the chat only moves over.

local plugin_stage = use "plugin-stage"
local window_frame = use "window-frame"

type Size = { width: number, height: number }
type Props = {
	app: any,
	n: number | string,
	room: number?,
	mod: string?,
	change_chat: string?,
	talk: any,
	there: boolean,
	staged: boolean?,
	main: boolean?,
	panes: { any }?,
	shown: boolean,
	place: any,
	taken: { width: number, height: number, wanted: number },
	roomy: Size,
	chat: Size,
}

return component {
	title = "Chat Stage",
	category = "Simple",
	icon = "columns-2",
	description = "One of Simple's chats with its window beside, under or behind it.",
	when = "Simple's shell only.",
	props = {
		["app"] = "the shell's `app`",
		["n"] = "names the chat, so each keeps its own splits",
		["room"] = "counts the times it was opened with no room for its window, which then asks again",
		["mod"] = "the window's mod",
		["change_chat"] = "the chat that owns an editable window",
		["talk"] = "the chat",
		["there"] = "its window is written, or a plugin has something there",
		["staged"] = "a plugin shows there instead (components/plugin-stage)",
		["main"] = "false while its own view shows elsewhere (components/window-places)",
		["panes"] = "its panes that show here: { key, title, min }",
		["shown"] = "and shows",
		["place"] = "the window's `tab.props`: { chat, width, height, small }",
		["taken"] = "what packages show around them takes from the app's window; `wanted` is the width of it all, once there is room",
		["roomy"] = "what the app's window grows to for a chat's window",
		["chat"] = "how large a chat alone is",
	},
	example = { n = 1, talk = ui.text "The chat", there = false, shown = false, place = {}, taken = { width = 0, height = 0, wanted = 0 }, roomy = { width = 1180, height = 760 }, chat = { width = 680, height = 480 } },

	build = function(props: Props)
		local app = props.app or { window = {} }
		local n, place, shown, taken, talk = props.n, props.place, props.shown, props.taken, props.talk
		local side = place.chat or "right"
		local width = math.clamp(tonumber(place.width) or 360, 280, 640)
		local height = math.clamp(tonumber(place.height) or 260, 160, 600)
		-- Its own id, so each chat's window asks for room once, and again each time
		-- its chat is opened without it.
		local grown = { width = props.roomy.width + taken.wanted, height = props.roomy.height + taken.height }
		local content = if props.staged then plugin_stage { n = n, width = grown.width, height = grown.height } else props.there and props.mod and window_frame { id = `w{n}-{props.room or 0}`, mod = props.mod, change_chat = props.change_chat, width = grown.width, height = grown.height, small = place.small == true, main = props.main, panes = props.panes }
		if side == "float" and shown then
			return ui.column {
				grow = true,
				gap = "none",
				content,
				ui.column { class = "floating-chat", width = width, height = height + 140, float = { at = "bottom-right", inset = 16 }, talk },
			}
		end
		-- How far it slides: what the chat leaves once the app's window has grown.
		local wide = (app.window.width or props.roomy.width + taken.width) - taken.width
		local high = (app.window.height or props.roomy.height + taken.height) - 40 - taken.height
		if not place.small then
			wide = math.max(wide, props.roomy.width)
			high = math.max(high, props.roomy.height - 40)
		end
		local function window_pane(at: string, size: number): any
			return ui.pane {
				class = "window-pane",
				size = math.max(size, 160),
				min = 160,
				gap = "none",
				visible = shown and side == at,
				lazy = true,
				side == at and content,
			}
		end
		local across = shown and side ~= "bottom"
		return ui.vsplit {
			id = `rows-{n}`,
			window_pane("bottom", high - height),
			ui.pane {
				size = if shown and side == "bottom" then height else nil,
				-- A launcher has less than a chat needs.
				min = math.clamp((app.window.height or props.chat.height) - 40 - taken.height, 60, 140),
				fixed = shown and side == "bottom",
				gap = "none",
				ui.hsplit {
					id = `split-{n}`,
					window_pane("right", wide - width),
					ui.pane { size = if across then width else nil, reset = width, min = 280, fixed = across, talk },
					window_pane("left", wide - width),
				},
			},
		}
	end,
}
