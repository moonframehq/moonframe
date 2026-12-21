-- The filters: status, categories, tags and trackers, each with its count.
-- A click sends the filter to the torrent provider, which keeps it. Rows
-- dragged from the list onto a category or tag set it; a right-click
-- starts, stops or removes everything in a filter (removing through the
-- toolbar's dialog, with its seeding warning).

local context_menu = use "context-menu"
local sidebar = use "sidebar"

local PROVIDER = "provider:torrent"

type State = { folded: { [string]: boolean }, ticket: number? }

local GROUPS = {
	{ key = "status", kind = "status", title = "Status" },
	{ key = "categories", kind = "category", title = "Categories" },
	{ key = "tags", kind = "tag", title = "Tags" },
	{ key = "trackers", kind = "tracker", title = "Trackers" },
}

local function detail(kind: string, item: any): string?
	if kind ~= "tracker" then
		return nil
	end
	local words = {}
	if item.private then
		table.insert(words, "private")
	end
	if (item.errors or 0) > 0 then
		table.insert(words, `{item.errors} error{item.errors == 1 and "" or "s"}`)
	end
	return #words > 0 and table.concat(words, " · ") or nil
end

return mod<<State>> {
	region = "left",
	title = "Filters",

	init = function(previous)
		return previous or { folded = {} }
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.toggle then
			state.folded[msg.toggle] = not state.folded[msg.toggle]
		elseif type(msg) == "table" and msg.remove_all then
			-- Show and check what the filter lists, then the toolbar's dialog
			-- asks once the provider answers this ticket, never before.
			state.ticket = (state.ticket or 0) + 1
			local filter = { kind = msg.remove_all.kind, id = msg.remove_all.id, ticket = state.ticket }
			return state, {
				{ to = PROVIDER, msg = { check_filter = filter, menu = false } },
				{ to = "toolbar", msg = { panel = "remove", ticket = state.ticket } },
			}
		end
		return state
	end,

	view = function(state, app)
		local torrent = app.torrent
		local filters = torrent and torrent.filters
		if not filters then
			return ui.column { grow = true }
		end
		local chosen = torrent.choice.filter
		local list = torrent.list
		local sections = {}
		for _, group in GROUPS do
			local section: { [any]: any } = {
				title = group.title,
				id = group.key,
				collapsed = state.folded[group.key],
				-- Status counts torrents; the others how many they list.
				count = group.kind == "status" and torrent.total or nil,
			}
			for _, item in filters[group.key] or {} do
				-- "Uncategorized" and the like only while they hold something.
				if item.id == "" and item.count == 0 then
					continue
				end
				local selected = chosen.kind == group.kind and chosen.id == item.id
				local filter = { kind = group.kind, id = item.id }
				local menu_id = `filter:{group.kind}:{item.id}`
				-- The menu is built only while open: the sidebar redraws with
				-- every change to the list.
				local open = list ~= nil and list.menu == menu_id
				local row = ui.item {
					item.label,
					detail = detail(group.kind, item),
					badge = tostring(item.count),
					selected = selected,
					msg = { filter = filter },
					context = if open then nil else { menu = menu_id },
					to = PROVIDER,
				}
				if open then
					row = context_menu {
						open = true,
						context = { menu = menu_id },
						dismiss = { menu = false },
						to = PROVIDER,
						items = {
							{ id = "start", label = `Start all in {item.label}`, icon = "play", msg = { start = { filter = filter } } },
							{ id = "stop", label = `Stop all in {item.label}`, icon = "pause", msg = { stop = { filter = filter } } },
							"separator",
							{ id = "remove", label = "Remove all…", icon = "trash-2", danger = true, msg = { remove_all = filter }, to = "filters" },
						},
						row,
					}
				end
				-- Torrents dragged onto a category or a tag take it.
				if group.kind == "category" or (group.kind == "tag" and item.id ~= "") then
					row = ui.column { gap = "none", accept = { drop_on = filter }, to = PROVIDER, row }
				end
				table.insert(section, row)
			end
			-- Status always shows; the others only once they hold something.
			if group.kind == "status" or #section > 0 then
				table.insert(sections, section)
			end
		end
		return sidebar { sections = sections }
	end,
}
