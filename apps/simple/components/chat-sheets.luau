-- The open chats side by side, each a sheet where a layout plugin put it
-- (components/layout-asks). A sheet may have a strip at its left with its
-- icon, which stays when the next one covers it; a click on either makes it
-- the current one.

type Column = { chats: { number }, width: number, full: number?, strip: number?, shut: boolean?, current: boolean? }
type Sheet = { n: number, title: string, icon: string, current: boolean?, busy: boolean?, waiting: boolean? }
type Props = {
	columns: { Column },
	-- How wide they are together.
	width: number,
	sheets: { Sheet },
	-- By number: what a chat draws, for those that show.
	talks: { [number]: any },
}

return component {
	title = "Chat Sheets",
	category = "Simple",
	icon = "columns-2",
	description = "Several of Simple's chats side by side, where a layout plugin put each.",
	when = "Simple's shell only: it hears `{ sheet = n }` as one is clicked.",
	props = {
		["columns"] = "where each goes, left to right: { chats, width, full, strip, shut, current }",
		["width"] = "how wide they are together: the current one gets what the others leave",
		["sheets"] = "the open chats: { n, title, icon, current, busy, waiting }",
		["talks"] = "what each chat draws, by its number",
	},
	styles = {
		[".chat-sheets"] = { clip = true },
		[".chat-sheet"] = { clip = true, background = "background", border = "right", border_color = "border", transition = "slide 220ms cubic-bezier(0.2, 0, 0, 1)" },
		[".chat-sheet-last"] = { clip = true, background = "background", transition = "slide 220ms cubic-bezier(0.2, 0, 0, 1)" },
		[".chat-strip"] = { background = "secondary/40", border = "right", border_color = "border", padding = { 12, 0 }, gap = 10 },
		[".chat-strip:selected"] = { background = "secondary" },
		[".chat-strip:hover"] = { background = "secondary" },
		[".chat-sheet-head"] = { padding = { 0, 8, 0, 14 }, border = "bottom", border_color = "border" },
	},
	example = {
		columns = { { chats = { 1 }, width = 38, strip = 38, shut = true }, { chats = { 2 }, width = 320, strip = 38, current = true } },
		width = 420,
		sheets = { { n = 1, title = "Fresh pasta for four", icon = "message-square" }, { n = 2, title = "Three days in Lisbon", icon = "map", current = true } },
		talks = { [2] = "The chat" },
	},

	build = function(props: Props)
		local by_n: { [number]: Sheet } = {}
		for _, sheet in props.sheets do
			by_n[sheet.n] = sheet
		end
		local function strip(sheet: Sheet, width: number): any
			return ui.column {
				class = "chat-strip",
				width = width,
				shrink = false,
				align = "center",
				selected = sheet.current == true,
				tooltip = sheet.title,
				accessibility_label = sheet.title,
				msg = { sheet = sheet.n },
				ui.icon { if sheet.waiting then "circle-help" elseif sheet.busy then "loader-circle" else sheet.icon, spin = sheet.busy and not sheet.waiting, tone = if sheet.waiting then "warning" elseif sheet.current then "accent" else "muted" },
			}
		end
		local function head(sheet: Sheet): any
			return ui.row {
				class = "chat-sheet-head",
				height = 38,
				shrink = false,
				align = "center",
				ui.text { sheet.title, size = "small", weight = "medium", truncate = true, tone = if sheet.current then nil else "muted" },
			}
		end
		-- The current one gets what the others leave.
		local others = 0
		for _, column in props.columns do
			others += if column.current then 0 else column.width
		end
		local row: { any } = {}
		for index, column in props.columns do
			local first = by_n[column.chats[1]]
			if not first then
				continue
			end
			local edge = column.strip or 0
			local wide = if column.current then math.max(props.width - others, edge) else column.width
			local inner: { any } = {}
			local waiting = false
			for _, n in if column.shut then {} else column.chats do
				local sheet = by_n[n]
				if sheet and props.talks[n] then
					waiting = waiting or sheet.waiting == true
					table.insert(inner, ui.column {
						key = `talk-{n}`,
						grow = true,
						gap = "none",
						-- As the button goes down, so what is under it is also clicked.
						pointer = if sheet.current then nil else { sheet = n },
						head(sheet),
						props.talks[n],
					})
				end
			end
			local last = index == #props.columns
			table.insert(row, ui.row {
				key = `sheet-{first.n}`,
				class = if last then "chat-sheet-last" else "chat-sheet",
				-- The width eases as a sheet turns into another kind, and not as
				-- the window is resized. What is in it has its last width from the
				-- start, so its edge slides and no line moves.
				state = if column.current then "current" elseif column.shut then "strip" else "covered",
				style = { width = wide },
				shrink = false,
				gap = "none",
				align = "stretch",
				column.strip and strip(first, column.strip),
				#inner > 0 and ui.column {
					-- One that asks something is laid out as wide as it shows: what
					-- it asks is read before it is answered.
					width = (if waiting then wide else column.full or wide) - edge,
					shrink = false,
					gap = "none",
					table.unpack(inner),
				},
			})
		end
		return ui.row { class = "chat-sheets", grow = true, gap = "none", align = "stretch", table.unpack(row) }
	end,
}
