-- Tidings cards and dense, one-line rows. Both use a windowed list.
local empty_state = use "empty-state"
local mail_row = use "mail-row"
local icon_button = use "icon-button"

local function compact(row: any, selected: boolean, narrow: boolean): Element
	local weight = if row.unread then "bold" else "medium"
	return ui.row {
		class = "mail-compact", align = "center", height = 36, selected = selected,
		msg = { open = row.id }, accessibility_label = `{row.from} · {row.subject}`,
		ui.row { width = 7, height = 7, shrink = false, style = { radius = 4, background = if row.unread then "accent" else nil } },
		icon_button { icon = "star", tooltip = if row.starred then "Unstar" else "Star", active = row.starred, size = "small", msg = { star = row.id } },
		ui.row { width = if narrow then 84 else 154, shrink = false, ui.text { row.from, truncate = true, weight = weight } },
		ui.row {
			grow = true, gap = "small", align = "center",
			ui.text { row.subject, weight = weight, truncate = true },
			#row.messages > 1 and ui.text { `({#row.messages})`, tone = "muted", size = "small" },
			not narrow and row.preview ~= "" and ui.text { `— {row.preview}`, truncate = true, tone = "muted" },
		},
		row.files and ui.icon { name = "paperclip", size = "small", tone = "muted" },
		row.time and ui.text { row.time, tone = "muted", size = "small" },
	}
end

local function draft_row(draft: any): Element
	return mail_row {
		from = if draft.to == "" then "No recipient" else `To {draft.to}`,
		subject = if draft.subject == "" then "(No subject)" else draft.subject,
		preview = string.sub(draft.body, 1, (utf8.offset(draft.body, 161) or (#draft.body + 1)) - 1),
		tag = { label = "Draft", tone = "warning" },
		msg = { resume = draft.id },
	}
end

return component {
	title = "Mail Threads",
	category = "Simple",
	description = "Virtual conversation and draft list for mail-workspace.",
	styles = {
		[".mail-compact"] = { padding = { 0, 12 }, gap = 8, border = "bottom", border_color = "border" },
		[".mail-compact:hover"] = { background = "list-hover" },
		[".mail-compact:selected"] = { background = "accent/12" },
	},
	example = { rows = {} },

	build = function(props: any)
		local rows = props.rows
		if #rows == 0 then
			return ui.column {
				grow = true, align = "center", justify = "center",
				empty_state {
					icon = if props.filtered then "mail-search" else "inbox",
					title = if props.filtered then "No matching conversations" elseif props.drafts then "No drafts" else "This mailbox is empty",
					action = if props.filtered then "Clear filters" else "New draft",
					msg = if props.filtered then "clear" else "compose",
				},
			}
		end
		return ui.list {
			id = if props.drafts then "drafts" elseif props.compact then "compact" else "threads",
			grow = true, count = #rows, row_height = if props.compact then 36 else 92, scroll_to = props.reveal,
			row = function(i: number)
				local row = rows[i]
				if props.drafts then
					return draft_row(row)
				end
				local selected = props.selected == row.id
				if props.compact then
					return compact(row, selected, props.narrow)
				end
				return mail_row {
					from = row.from, subject = row.subject, preview = row.preview, time = row.time,
					unread = row.unread, count = #row.messages, starred = row.starred, attachment = row.files,
					tag = row.original.tag and { label = row.original.tag }, selected = selected,
					msg = { open = row.id }, star = { star = row.id },
				}
			end,
		}
	end,
}
