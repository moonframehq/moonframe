-- The notes made on a video, in a row: a click opens one, its cross removes
-- it, and the last copies them all in words an agent can follow. It changes
-- nothing itself: a click is told to what draws it.

local icon_button = use "icon-button"

type Mark = { x: number, y: number, width: number, height: number }
type Note = { at: number, path: string, source: number, text: string, mark: Mark? }
type Props = { notes: { Note }, title: string? }

local function clock(seconds: number): string
	local whole = math.max(0, math.floor(seconds + 0.001))
	return string.format("%d:%02d", whole // 60, whole % 60)
end
local function percent(fraction: number): string
	return `{math.floor(fraction * 100 + 0.5)}%`
end

-- What an agent reads of the notes: which file, when, and where to look.
local function told(props: Props): string
	local lines = { `About the video{if props.title then ` "{props.title}"` else ""}:` }
	for _, note in props.notes do
		local mark = note.mark
		local where = if mark then `, circled {percent(mark.x)} to {percent(mark.x + mark.width)} across and {percent(mark.y)} to {percent(mark.y + mark.height)} down` else ""
		table.insert(lines, `- At {clock(note.at)} ({clock(note.source)} in {note.path}){where}: {note.text}`)
	end
	return table.concat(lines, "\n")
end

return component {
	title = "Clip Notes",
	category = "Data",
	icon = "pencil",
	description = "The notes made on a video in a row, each with its moment, and one button that copies them all in words an agent can follow.",
	when = "Notes on moments of a video. `clip-editor` draws it already.",
	props = {
		["notes"] = "the notes: { at, path, source, text, mark? }, `at` in the video's seconds, `source` in the file's, `mark` a part of the picture as { x, y, width, height } from 0 to 1. A click sends { look = index }, the cross { drop = index }",
		["title"] = "the video's name, said with what is copied",
	},
	styles = {
		[".clip-note"] = { padding = { 6, 10 }, radius = 8, background = "muted" },
		[".clip-note:hover"] = { background = "list-hover" },
	},
	example = { title = "The calculator", notes = { { at = 4, path = "/Users/you/clips/calculator.mp4", source = 6, text = "Make the total larger", mark = { x = 0.6, y = 0.1, width = 0.3, height = 0.2 } } } },

	build = function(props: Props)
		local notes: { any } = {}
		for index, note in props.notes do
			notes[index] = ui.row {
				class = "clip-note", shrink = false, align = "center", gap = "small", msg = { look = index }, tooltip = note.text,
				ui.text { clock(note.at), size = "small", tone = "muted" },
				ui.column { width = if #note.text > 32 then 220 else nil, ui.text { note.text, size = "small", truncate = true } },
				icon_button { icon = "x", size = "small", tooltip = "Remove this note", msg = { drop = index } },
			}
		end
		table.insert(notes, ui.row { class = "clip-note", shrink = false, align = "center", gap = "small", copy = told(props), ui.icon { name = "copy", size = "small" }, ui.text { "Copy notes for the chat", size = "small" } })
		return ui.row { shrink = false, gap = "small", scroll = true, scrollbar = false, table.unpack(notes) }
	end,
}
