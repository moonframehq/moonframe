-- What goes with the next message, over a chat's box: files, a live pinned
-- context chip from the app beside the chat, and what a new chat starts from.

type Chip = { icon: string?, label: string, msg: any }
type Pin = { id: string?, icon: string?, label: string, text: string?, by: string?, msg: any }

type Props = { files: { string }, start: Chip?, pin: Pin?, pin_open: boolean? }

local function pin_chip(pin: Pin, open: boolean): any
	local dismiss_to = if pin.msg ~= nil then "parent" else nil
	local dismiss_msg = if pin.msg ~= nil then pin.msg else { unpin = pin.id or pin.label }
	local icon_name = (pin.icon or "layers") :: any
	local body = pin.text or pin.label
	local inspect_tip = if pin.by and pin.by ~= "" then `{pin.by} · Sent with your next message` else "Sent with your next message"
	local pill = ui.row {
		class = "agent-chat-pin",
		max_width = 320,
		gap = "small",
		align = "center",
		hug = true,
		ui.row {
			gap = "small",
			align = "center",
			hug = true,
			tooltip = inspect_tip,
			msg = { open = if open then "" else "pin" },
			ui.icon { name = icon_name, size = "small", tone = "accent" },
			ui.text { pin.label, size = "small", truncate = true },
		},
		ui.button { icon = "close", small = true, variant = "ghost", tooltip = "Remove context", msg = dismiss_msg, to = dismiss_to },
	}
	return ui.popover {
		open = open,
		dismiss = { open = "" },
		side = "top",
		align = "start",
		width = 340,
		content = ui.column {
			class = "chat-pin-popover",
			gap = "small",
			ui.row {
				gap = "small",
				align = "center",
				ui.icon { name = icon_name, size = "small", tone = "accent" },
				ui.text { pin.by or "Context", size = "small", weight = "semibold", truncate = true },
				ui.spacer(),
				ui.button { "Remove", small = true, variant = "ghost", msg = dismiss_msg, to = dismiss_to },
			},
			ui.text { pin.label, size = "small", tone = "muted", truncate = true },
			ui.divider(),
			ui.column {
				max_height = 220,
				scroll = true,
				ui.text { body, size = "small", wrap = true },
			},
			ui.text { "Sent with your next message.", size = "small", tone = "muted" },
		},
		pill,
	}
end

return component {
	title = "Chat Files",
	category = "Data",
	icon = "paperclip",
	description = "The files and pinned context chips attached to a message being written, with an × each, after the one a new chat starts from.",
	when = "Over a chat's box; `agent-chat` draws it already. Its messages go to the module that draws it.",
	props = {
		["files"] = "their paths; the × of the one at `index` sends `{ unfile = index }`",
		["start"] = "one more chip before them, { icon?, label, msg }; its × sends `msg` to the parent of the module that draws it",
		["pin"] = "live surface context chip, { id?, icon?, label, text?, by?, msg? }; extra `text` beyond `label` shows visibly under the chips so nothing reaches the agent unread",
		["pin_open"] = "true while the pinned context popover is open",
	},
	styles = {
		[".agent-chat-pin"] = { background = "accent/10", border = true, border_color = "accent/25", radius = 6, padding = { 2, 4, 2, 8 } },
		[".agent-chat-pin-detail"] = { background = "secondary", border = true, border_color = "border", radius = 8, padding = { 6, 10 } },
		[".chat-pin-popover"] = { padding = 12 },
	},
	example = {
		files = { "/tmp/route.gpx", "/tmp/photo.png" },
		pin = { id = "cut-5", icon = "film", label = "Cut 05 · 0:44:07", text = "Film: JD · Film\nCut: Cut 05\nTimecode: 0:44:07", by = "Studio" },
	},

	build = function(props: Props)
		local function chip(icon: any, label: string, close: any): any
			return ui.row { class = "agent-chat-file", gap = "small", align = "center", hug = true, icon, ui.text { label, size = "small" }, close }
		end
		local chips: { any } = {}
		local start = props.start
		if start then
			local icon = start.icon and ui.icon { name = start.icon :: any, size = "small", tone = "accent" }
			table.insert(chips, chip(icon, start.label, ui.button { icon = "close", small = true, variant = "ghost", msg = start.msg, to = "parent" }))
		end
		local pin = props.pin
		if pin then
			table.insert(chips, pin_chip(pin, props.pin_open == true))
		end
		for index, path in props.files do
			local name = string.match(path, "[^/\\]+$") or path
			-- A long paste's file is named by what it holds.
			if string.match(name, "^pasted%-%x+%.txt$") then
				name = "Pasted text"
			end
			table.insert(chips, chip(ui.icon { name = "paperclip", size = "small" }, name, ui.button { icon = "close", small = true, variant = "ghost", msg = { unfile = index } }))
		end
		local extra: string? = if pin and pin.text and pin.text ~= "" and pin.text ~= pin.label then pin.text else nil
		if not extra then
			return ui.row { gap = "small", wrap = true, table.unpack(chips) }
		end
		-- Show extra pinned text visibly over the box so nothing rides along unread.
		return ui.column {
			gap = "small",
			ui.row { gap = "small", wrap = true, table.unpack(chips) },
			ui.column {
				class = "agent-chat-pin-detail",
				ui.text { extra, size = "small", tone = "muted", wrap = true },
			},
		}
	end,
}
