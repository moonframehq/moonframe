-- Handing a diagram out of `diagram-board`: `diagram_export {}` gives the
-- functions. The button's menu saves the page on show as PNG or SVG, where
-- the user says in the system's save panel, and copies it as Mermaid.
--
-- `ui.diagram` does the work: it is asked with its `export` prop and answers
-- `exported`. A mod can't write the clipboard, so the menu asks for the
-- Mermaid text for as long as it is open, and its row copies it as the user
-- clicks. The canvas tells it anew as the page changes.

local icon_button = use "icon-button"
local menu = use "menu"

type Ask = { format: string, page: string, seq: number, to: string? }
-- Kept in the board's state, as `export`.
type Export = {
	-- Numbers what is asked, as the canvas does each once.
	last: number,
	ask: Ask?,
	-- The number the open menu asks with.
	open: number?,
	-- A page as Mermaid, by the `seq` it was asked with.
	mermaid: { seq: string, text: string }?,
	-- Why the last file was not saved.
	problem: string?,
}
type State = { export: Export, page: string?, [string]: any }

-- Longest name to suggest, in bytes; a file's is at most 255.
local LONGEST = 200

-- Nothing asked before a reload is still wanted.
local function init(state: any)
	local before = state.export
	state.export = { last = if type(before) == "table" and type(before.last) == "number" then before.last else 0 }
end

-- `title` as a file's name: no folder, and not a hidden one.
local function file_name(title: string, format: string): string
	local name = string.gsub(title, "[/\\:%c]", "-")
	name = string.match(name, "^[%s%.]*(.-)%s*$") or ""
	if name == "" or #name > LONGEST then
		name = "Diagram"
	end
	return `{name}.{format}`
end

-- What the open menu asks for the text of `page` with: each its own, so the
-- text of one is never taken for another's.
local function text_seq(export: Export, page: string): string?
	return if export.open then `{export.open}/{page}` else nil
end

-- What `msg` does to the exports of `page`, the one on show, and what to
-- send; nil when it is not about them.
local function update(state: State, msg: any, page: string, title: string): { any }?
	local export = state.export
	if msg == "export" then
		export.mermaid = nil
		export.problem = nil
		if export.open then
			export.open = nil
		else
			export.last += 1
			export.open = export.last
		end
		return {}
	elseif msg == "close-export" then
		export.open, export.mermaid = nil, nil
		return {}
	elseif msg == "close-export-problem" then
		export.problem, export.ask = nil, nil
		return {}
	elseif type(msg) ~= "table" then
		return nil
	elseif msg.hand_out then
		export.open, export.mermaid = nil, nil
		if msg.hand_out == "mermaid" then
			-- The click copied it.
			return {}
		end
		return {
			{
				to = "app:pick",
				msg = { kind = "save", name = file_name(title, msg.hand_out), reply = { save_export = msg.hand_out, page = page } },
			},
		}
	elseif msg.save_export then
		if msg.path then
			-- The one they asked for, though another may have come to the front.
			state.page = msg.page
			export.last += 1
			export.problem = nil
			export.ask = { format = msg.save_export, page = msg.page, seq = export.last, to = msg.path }
		end
		return {}
	elseif msg.exported then
		local answer = msg.exported
		if answer.format == "mermaid" then
			if answer.seq == text_seq(export, page) then
				export.mermaid = if answer.text then { seq = answer.seq, text = answer.text } else nil
			end
			return {}
		end
		local asked = export.ask
		if asked and asked.seq == answer.seq then
			export.ask = nil
		end
		if answer.error then
			export.problem = answer.error
		end
		return {}
	end
	return nil
end

-- The canvas's `export` prop while it shows `page`.
local function asked(state: State, page: string): any
	local now = state.export.ask
	if now and now.page == page then
		return { format = now.format, seq = now.seq, to = now.to }
	end
	local seq = text_seq(state.export, page)
	return if seq then { format = "mermaid", seq = seq } else nil
end

-- The toolbar's button and its menu while `page` shows; `blank` when there is
-- nothing to export.
local function button(state: State, page: string, blank: boolean): any
	local export = state.export
	local mermaid = export.mermaid
	local text = if mermaid and mermaid.seq == text_seq(export, page) then mermaid.text else nil
	return ui.popover {
		class = "diagram-export-menu",
		open = export.open ~= nil,
		dismiss = "close-export",
		side = "bottom",
		align = "end",
		width = 270,
		content = menu {
			event = "hand_out",
			items = {
				{ heading = "This tab" },
				{ id = "png", label = "PNG…", icon = "image", disabled = blank },
				{ id = "svg", label = "SVG…", icon = "pen-tool", disabled = blank },
				{ id = "mermaid", label = "Copy as Mermaid", icon = "copy", shortcut = "cmd-c", copy = text, disabled = blank or text == nil },
			},
		},
		ui.button { "Export", icon = "download", msg = "export", variant = "outline", small = true },
	}
end

-- Says why a file was not saved, until dismissed. `pages` are those there
-- are: one an agent took away since the user chose it has no canvas to answer.
local function note(state: State, pages: { any }): any
	local export = state.export
	local problem = export.problem
	if export.ask and not problem then
		problem = "its tab was removed"
		for _, page in pages do
			if page.id == export.ask.page then
				problem = nil
			end
		end
	end
	return problem
		and ui.row {
			class = "diagram-board-note",
			align = "center",
			ui.row { grow = true, ui.text { `The diagram was not saved: {problem}`, size = "small", tone = "danger", wrap = true } },
			icon_button { icon = "x", tooltip = "Dismiss", msg = "close-export-problem", size = "small" },
		}
end

local all = {
	init = init,
	update = update,
	asked = asked,
	button = button,
	note = note,
}

return component {
	title = "Diagram Export",
	category = "Data",
	icon = "download",
	description = "The functions behind the Export button of `diagram-board`: the page on show saved as PNG or SVG, or copied as Mermaid; it draws nothing by itself.",
	when = "Inside `diagram-board` only, which has the button already. For a canvas of your own give `ui.diagram` its `export`.",
	props = {},
	styles = {
		-- The menu's rows bring their own room.
		[".diagram-export-menu"] = { padding = 0, radius = 10 },
	},
	example = { shows = true },

	build = function(props: any): any
		return if props.shows then ui.text { "Exports a diagram", tone = "muted" } else all
	end,
}
