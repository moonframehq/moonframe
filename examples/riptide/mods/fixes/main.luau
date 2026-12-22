-- What to fix: every problem Riptide knows of in one list (tracker errors,
-- stalled downloads, missing files, metadata that never came, the VPN guard
-- holding, an engine that does not answer, a full disk, failing feeds),
-- each with the button that fixes it and Hide, which keeps it out of the
-- list until it changes. The provider finds them (fixes.rs) and publishes
-- the list only while this page shows. Buttons send straight from the
-- click, never from update.

local empty_state = use "empty-state"
local loading = use "loading"

local PROVIDER = "provider:torrent"

local function row(issue: any)
	local buttons: { [any]: any } = { gap = "small", shrink = false }
	for i, action in issue.actions or {} do
		table.insert(buttons, ui.button {
			action.label,
			small = true,
			variant = if i == 1 then "primary" else "outline",
			msg = action.action.msg,
			to = action.action.to or PROVIDER,
		})
	end
	table.insert(buttons, ui.button {
		"Hide", small = true, variant = "ghost", icon = "eye-off",
		tooltip = "Keep it out of the list until it changes",
		msg = { fix_hide = issue.id }, to = PROVIDER,
	})
	return ui.row {
		align = "center", shrink = false, gap = "normal",
		ui.icon { name = issue.icon, tone = if issue.level == "error" then "danger" else "warning" },
		ui.column {
			grow = true, gap = "small",
			ui.text { issue.title, weight = "semibold", truncate = true, tooltip = issue.title },
			ui.text { issue.detail, tone = "muted", size = "small", truncate = true, tooltip = issue.detail },
		},
		ui.row(buttons),
	}
end

return mod<<{}>> {
	title = "Fix", region = "fixes",

	init = function()
		return {}
	end,

	update = function(state)
		return state
	end,

	view = function(_, app)
		local data = app.torrent
		local fixes = data and data.fixes
		if not fixes or not fixes.list then
			return loading { block = true, text = "Looking for problems…" }
		end
		local header = ui.row {
			align = "center", shrink = false,
			ui.text { "What to fix", weight = "bold", size = "large" },
			ui.spacer(),
			fixes.hidden > 0 and ui.button {
				`Show {fixes.hidden} hidden`, small = true, variant = "ghost", icon = "eye",
				msg = { fix_unhide = true }, to = PROVIDER,
			} or nil,
		}
		local list: { [any]: any } = { scroll = true, grow = true, gap = "normal", style = { padding = 20 }, header }
		if #fixes.list == 0 then
			table.insert(list, empty_state {
				icon = "circle-check", title = "Nothing to fix",
				message = if fixes.hidden > 0 then "Hidden problems stay out of the list until they change." else "Tracker errors, stalled downloads, missing files and the VPN guard show here.",
			})
		end
		for _, issue in fixes.list do
			table.insert(list, ui.divider())
			table.insert(list, row(issue))
		end
		if fixes.more > 0 then
			table.insert(list, ui.text { `And {fixes.more} more: fix these first.`, tone = "muted" })
		end
		return ui.column(list)
	end,
}
