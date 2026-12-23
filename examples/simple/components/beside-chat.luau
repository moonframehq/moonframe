-- A chat and its window beside it. The chat is always the same pane of the
-- same splits, with room for the window on each side of it, so the window
-- slides in and the chat only moves over.

local window_frame = use "window-frame"

type Props = {
	window: { width: number?, height: number? }?,
	n: number | string,
	room: number?,
	name: string?,
	talk: any,
	there: boolean?,
	shown: boolean?,
	place: any?,
	taken: { width: number, height: number, wanted: number }?,
	full: { width: number, height: number }?,
	chat_height: number?,
}

return component {
	title = "Beside Chat",
	category = "Simple",
	icon = "panel-left",
	description = "A chat beside its window mod, sliding in on the side the mod's `tab.props` asks for.",
	when = "Simple's shell only.",
	props = {
		["window"] = "`app.window`, for the current window size",
		["n"] = "key of this chat or received copy",
		["room"] = "count of times it was opened without room, for `window-frame`'s id",
		["name"] = "mod name shown beside the chat",
		["talk"] = "the chat element",
		["there"] = "whether the mod is mounted",
		["shown"] = "whether the mod's pane is visible",
		["place"] = "the mod's `tab.props` (`chat`, `width`, `height`, `small`)",
		["taken"] = "space packages take around the chat (`width`, `height`, `wanted`)",
		["full"] = "the app window size a full window mod asks for (`width`, `height`)",
		["chat_height"] = "fallback chat height when the window size is unknown",
	},
	example = {
		n = 1,
		talk = ui.text { "Chat" },
	},

	build = function(props: Props)
		local place = props.place or {}
		local taken = props.taken or { width = 0, height = 0, wanted = 0 }
		local window: { width: number?, height: number? } = props.window or {}
		local full = props.full or { width = 1180, height = 760 }
		local chat_height = props.chat_height or 480
		local n = props.n
		local room = props.room or 0
		local shown = props.shown == true
		local side = place.chat or "right"
		local width = math.clamp(tonumber(place.width) or 360, 280, 640)
		local height = math.clamp(tonumber(place.height) or 260, 160, 600)
		-- Its own id, so each chat's window asks for room once, and again each time
		-- its chat is opened without it.
		local content = props.there == true and window_frame { id = `w{n}-{room}`, mod = props.name, width = full.width + taken.wanted, height = full.height + taken.height, small = place.small == true }
		if side == "float" and shown then
			return ui.column {
				grow = true,
				gap = "none",
				content,
				ui.column { class = "floating-chat", width = width, height = height + 140, float = { at = "bottom-right", inset = 16 }, props.talk },
			}
		end
		-- How far it slides: what the chat leaves once the app's window has grown.
		local wide = (window.width or full.width + taken.width) - taken.width
		local high = (window.height or full.height + taken.height) - 40 - taken.height
		if not place.small then
			wide = math.max(wide, full.width)
			high = math.max(high, full.height - 40)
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
				min = math.clamp((window.height or chat_height) - 40 - taken.height, 60, 140),
				fixed = shown and side == "bottom",
				gap = "none",
				ui.hsplit {
					id = `split-{n}`,
					window_pane("right", wide - width),
					ui.pane { size = if across then width else nil, reset = width, min = 280, fixed = across, props.talk },
					window_pane("left", wide - width),
				},
			},
		}
	end,
}
