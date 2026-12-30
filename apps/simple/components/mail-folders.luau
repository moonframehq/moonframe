-- Full-height sidebar on desktop, opened in place on small panels.
local avatar = use "avatar"
local icon_button = use "icon-button"

local folders = {
	{ id = "inbox", label = "Inbox", icon = "inbox" },
	{ id = "starred", label = "Starred", icon = "star" },
	{ id = "drafts", label = "Drafts", icon = "file-pen" },
	{ id = "sent", label = "Sent", icon = "send" },
	{ id = "archive", label = "Archive", icon = "archive" },
	{ id = "all", label = "All mail", icon = "mails" },
}

local function link(id: string, label: string, icon: string, count: number?, selected: string): Element
	return ui.row {
		class = "mail-nav-item", align = "center", selected = id == selected,
		msg = { folder = id }, accessibility_label = label,
		ui.icon { name = icon :: any, size = "small" },
		ui.text { label, weight = if id == selected then "semibold" else "medium", truncate = true },
		ui.spacer(),
		count and count > 0 and ui.text { tostring(count), size = "small", tone = "muted" },
	}
end

return component {
	title = "Mail Folders",
	category = "Simple",
	description = "Accounts, folders and local draft counts for mail-workspace.",
	styles = {
		[".mail-nav-item"] = { gap = 9, padding = { 7, 10 }, radius = 8 },
		[".mail-nav-item:hover"] = { background = "list-hover" },
		[".mail-nav-item:selected"] = { background = "accent/12", color = "accent" },
	},
	example = { accounts = { { id = "home", name = "Personal" } }, active = "home", folder = "inbox", counts = { inbox = 8 } },

	build = function(props: any)
		local items: { Element } = {}
		for _, account in props.accounts do
			local label = account.name or account.id
			table.insert(items, ui.row {
				class = "mail-nav-item", selected = props.active == account.id, align = "center",
				msg = { account = account.id }, accessibility_label = label,
				avatar { name = label, size = "small", shape = "circle" },
				ui.column {
					grow = true, gap = "none",
					ui.text { label, truncate = true, weight = "semibold" },
					ui.text { if account.live then "Read only" else account.email or "Local mail", tone = "muted", size = "small", truncate = true },
				},
			})
		end
		local links: { Element } = {}
		local known = {}
		for _, folder in folders do
			known[folder.id] = true
			if props.live and folder.id ~= "inbox" then
				continue
			end
			local count = if folder.id == "drafts" then props.drafts else props.counts[folder.id]
			table.insert(links, link(folder.id, folder.label, folder.icon, count, props.folder))
		end
		local extra = {}
		for id in props.folders or {} do
			if not known[id] then
				table.insert(extra, id)
			end
		end
		table.sort(extra)
		for _, id in extra do
			table.insert(links, link(id, id, "folder", props.counts[id], props.folder))
		end
		return ui.column {
			grow = props.narrow, width = if props.narrow then nil else 194, shrink = false, scroll = "y",
			style = { padding = 10, gap = 3, background = "secondary", border = "right", border_color = "border" },
			ui.row {
				align = "center", style = { padding = { 4, 8, 8, 8 } },
				ui.text { "Accounts", size = "small", weight = "semibold", tone = "muted" },
				ui.spacer(),
				props.narrow and icon_button { icon = "x", size = "small", tooltip = "Close folders", msg = "folders" },
			},
			ui.column { gap = "none", table.unpack(items) },
			ui.text { "Mailboxes", size = "small", weight = "semibold", tone = "muted", style = { padding = { 16, 8, 6, 8 } } },
			table.unpack(links),
		}
	end,
}
