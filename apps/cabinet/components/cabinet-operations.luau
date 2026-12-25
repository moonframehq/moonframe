local function action(job: any, verb: string): Data
	return { operation = { id = job.id, item = job.item, action = verb } }
end

local function sheet(title: string, cancel: any, body: any, buttons: any)
	return ui.overlay {
		place = "center", open = true, dismiss = cancel, keys = { escape = cancel },
		content = ui.column {
			width = 460, gap = "none", surface = "background", border = "all",
			style = { radius = 12, shadow = { color = "#000000/24", y = 12, blur = 28 } },
			ui.row { padding = "normal", border = "bottom", ui.text { title, weight = "semibold", truncate = true } },
			body,
			ui.row {
				padding = "normal", gap = "small", justify = "end", border = "top",
				ui.button { "Cancel", variant = "ghost", msg = cancel },
				table.unpack(buttons),
			},
		},
	}
end

local function conflict(job: any)
	local buttons: { any } = {
		ui.button { "Skip", variant = "outline", msg = action(job, "skip") },
	}
	if job.replace then
		table.insert(buttons, ui.button { "Replace", variant = "outline", msg = action(job, "replace") })
	end
	table.insert(buttons, ui.button { "Keep Both", variant = "primary", msg = action(job, "keep") })
	return sheet("An item with this name already exists", action(job, "cancel"), ui.column {
		gap = "small", padding = "normal",
		ui.text { job.name, weight = "semibold", wrap = true },
		ui.text { job.destination, size = "small", tone = "muted", wrap = true },
		ui.text {
			if job.replace then "Replace moves the existing file to Trash. Keep Both gives the incoming file a new name."
			else "Keep Both gives the incoming item a new name. Skip leaves it where it is.",
			wrap = true,
		},
	}, buttons)
end

local function chooser(choice: any)
	local items: { any } = {}
	for i, app in choice.apps do
		table.insert(items, ui.row {
			align = "center", gap = "small", padding = "small",
			class = "cab-nav", msg = { desktop = { id = choice.id, index = i } },
			ui.icon { "layout-grid", tone = "accent" },
			ui.column {
				grow = true, gap = "none",
				ui.text { app.name, weight = "medium" },
				ui.text { app.path, tone = "muted", size = "small", truncate = true },
			},
			ui.icon { "chevron-right", size = "small", tone = "muted" },
		})
	end
	return sheet("Open “" .. choice.name .. "” with", { desktop = { id = choice.id } }, ui.column {
		height = math.min(330, #items * 60 + 20), scroll = "y", padding = "small", gap = "none",
		table.unpack(items),
	}, {})
end

return component {
	title = "Cabinet File Operations",
	category = "Feedback",
	icon = "copy",
	description = "Transfer progress, recoverable conflicts, completed items and application choices.",
	when = "A file operation is active or an application choice is pending.",
	props = { job = "current transfer", choice = "pending Open With request", details = "expanded job id" },
	example = { job = { id = 1, action = "Copy", name = "Photos", done = 2, total = 8, size = "3 MB", phase = "running" } },
	build = function(props: any)
		local job = props.job
		if job and job.phase == "conflict" then return conflict(job) end
		if props.choice then return chooser(props.choice) end
		local busy = job.phase == "running" or job.phase == "canceling"
		local summary = `{job.action} · {job.done} of {job.total}`
		if (job.skipped or 0) > 0 then summary ..= ` · {job.skipped} skipped` end
		local detail = if busy then `{job.name} · {job.size}` else job.phase
		local expanded = props.details == job.id and job.results
		return ui.column {
			gap = "none", border = "bottom",
			ui.row {
				align = "center", gap = "small", style = { padding = { 6, 12 } },
				ui.icon { "copy", size = "small", tone = "accent" },
				ui.text { summary, size = "small", weight = "semibold" },
				ui.text { detail, size = "small", tone = "muted", truncate = true },
				ui.spacer(),
				job.retry and ui.button { "Retry Unfinished", small = true, variant = "outline", msg = action(job, "retry") } or nil,
				not busy and ui.button {
					if expanded then "Hide" else "Details", small = true, variant = "ghost", msg = { details = job.id },
				} or nil,
				ui.button {
					if busy then "Cancel" else "Dismiss", small = true, variant = "ghost",
					disabled = job.phase == "canceling", msg = action(job, if busy then "cancel" else "dismiss"),
				},
			},
			expanded and ui.column {
				height = math.min(168, #job.results * 48),
				ui.list {
					id = "transfers-" .. tostring(job.id), grow = true, count = #job.results, row_height = 48,
					row = function(i: number)
						local item = job.results[i]
						return ui.column {
							gap = "none", style = { padding = { 4, 12 } },
							ui.text { item.source, size = "small", truncate = true },
							ui.text { item.target or item.status, size = "small", tone = "muted", truncate = true },
						}
					end,
				},
			} or nil,
		}
	end,
}
