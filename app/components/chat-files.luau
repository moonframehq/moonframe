-- What goes with the next message, over a chat's box: files, and what a new
-- chat starts from.

type Chip = { icon: string?, label: string, msg: any }

type Props = { files: { string }, start: Chip? }

return component {
	title = "Chat Files",
	category = "Data",
	icon = "paperclip",
	description = "The files attached to a message being written, as chips with an × each, after the one a new chat starts from.",
	when = "Over a chat's box; `agent-chat` draws it already. Its messages go to the module that draws it.",
	props = {
		["files"] = "their paths; the × of the one at `index` sends `{ unfile = index }`",
		["start"] = "one more chip before them, { icon?, label, msg }; its × sends `msg` to the parent of the module that draws it",
	},
	example = { files = { "/tmp/route.gpx", "/tmp/photo.png" } },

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
		for index, path in props.files do
			local name = string.match(path, "[^/\\]+$") or path
			-- A long paste's file is named by what it holds.
			if string.match(name, "^pasted%-%x+%.txt$") then
				name = "Pasted text"
			end
			table.insert(chips, chip(ui.icon { name = "paperclip", size = "small" }, name, ui.button { icon = "close", small = true, variant = "ghost", msg = { unfile = index } }))
		end
		return ui.row { gap = "small", wrap = true, table.unpack(chips) }
	end,
}
