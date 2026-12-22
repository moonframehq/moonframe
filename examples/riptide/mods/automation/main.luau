local checkbox = use "checkbox"
local form_grid = use "form-grid"
local loading = use "loading"
local PROVIDER = "provider:torrent"

local function blank()
	return { enabled = true, notify = true, seed = false, name = "" } :: any
end

local function editor(draft: any)
	local rows: { any } = {}
	for _, spec in {
		{ "name", "Rule name", "Completed episodes" },
		{ "contains", "Title includes", "Any title" },
		{ "category", "Category", "Any category" },
		{ "with_tag", "Has tag", "Any tag" },
		{ "tag", "Add tag", "Optional" },
		{ "folder", "Move to", "Absolute path on this server" },
	} do
		local key = spec[1]
		table.insert(rows, { label = spec[2], control = ui.input {
			id = "completion-" .. key, value = draft[key] or "", change = { edit = key }, placeholder = spec[3], grow = true,
		} })
	end
	return ui.column {
		width = 390, gap = "normal", scroll = true, style = { padding = 20 },
		ui.text { "When a download completes", weight = "semibold" },
		form_grid { label_width = 110, rows = rows },
		checkbox { label = "Show a notification", checked = draft.notify, msg = "notify" },
		checkbox { label = "Stop once tracker targets are met", checked = draft.seed, msg = "seed" },
		ui.text { "Public torrents can stop immediately. Private torrents use the rules in Trackers. Shared files stay in place.", tone = "muted", wrap = true },
		checkbox { label = "Rule enabled", checked = draft.enabled, msg = "enabled" },
		ui.row {
			ui.button { "Save rule", variant = "primary", disabled = draft.name == "", msg = { automation = draft }, to = PROVIDER },
			ui.button { "Clear", variant = "ghost", msg = "new" },
		},
	}
end

return mod<<{ draft: any }>> {
	title = "Automation", region = "automation",

	init = function()
		return { draft = blank() }
	end,

	update = function(state, msg)
		if msg == "reset" then
			return { draft = blank() }
		elseif type(msg) == "table" then
			if msg.edit then
				state.draft[msg.edit] = msg.value or ""
			elseif msg.rule then
				state.draft = table.clone(msg.rule)
			end
		elseif msg == "new" then
			state.draft = blank()
		elseif msg == "notify" or msg == "enabled" or msg == "seed" then
			state.draft[msg] = not state.draft[msg]
		end
		return state
	end,

	view = function(state, app)
		local data = app.torrent
		local page = data and data.automation
		if not page then
			return loading { block = true, text = "Reading rules…" }
		end
		local list: { [any]: any } = { scroll = true, grow = true, gap = "normal", style = { padding = 20 } }
		table.insert(list, ui.row {
			ui.text { "Automation", weight = "bold", size = "large" }, ui.spacer(),
			ui.button { "New rule", small = true, variant = "outline", icon = "plus", msg = "new" },
		})
		table.insert(list, ui.text { "The first matching rule runs while Riptide is open. Saving the same name replaces a rule.", tone = "muted", wrap = true })
		for _, rule in page.rules or {} do
			table.insert(list, ui.divider())
			table.insert(list, ui.row {
				align = "center", shrink = false,
				ui.icon { rule.enabled and "circle-check" or "circle-pause", tone = if rule.enabled then "success" else "muted" },
				ui.column {
					grow = true, gap = "small",
					ui.text { rule.name, weight = "semibold", truncate = true },
					ui.text { if rule.category ~= "" then rule.category else "All categories", tone = "muted", size = "small" },
				},
				ui.button { "Edit", variant = "outline", small = true, msg = { rule = rule } },
				ui.button { "Remove", variant = "ghost", small = true, msg = { automation = { name = rule.name, remove = true } }, to = PROVIDER },
			})
		end
		table.insert(list, ui.divider())
		table.insert(list, ui.text { `Waiting for tracker targets · {page.waiting}`, tone = "muted" })
		if data.action_error then
			table.insert(list, ui.text { data.action_error, tone = "danger", wrap = true })
		end
		for _, line in page.recent or {} do
			table.insert(list, ui.text { tostring(line), truncate = true, tooltip = tostring(line) })
		end
		table.insert(list, ui.mount "desktop")
		return ui.row { grow = true, gap = "none", ui.column(list), ui.divider(), editor(state.draft) }
	end,
}
