-- The Options tab: per-torrent speed limits, share limits and the action on
-- reaching them, download order, super seeding and force start, and the
-- torrent's place in the queue. With several rows checked it acts on all of
-- them. Switches act at once; typed limits wait for their Save button. Each
-- control sends straight to the provider (the drawing mod must be a writer);
-- typing goes to the drawing mod as { edit = key, value }.

local form_grid = use "form-grid"
local segmented = use "segmented"
local switch = use "switch"

local PROVIDER = "provider:torrent"

type Props = {
	options: any,
	draft: { [string]: any },
	target: any,
	name: string?,
	torrent: string?,
}

local MODES = {
	{ id = "global", label = "Global" },
	{ id = "none", label = "None" },
	{ id = "own", label = "Own" },
}

local ACTIONS = {
	{ id = "Default", label = "As in Settings" },
	{ id = "Stop", label = "Stop" },
	{ id = "EnableSuperSeeding", label = "Super seed" },
}

local QUEUE = {
	{ id = "top", label = "Top", icon = "chevrons-up" },
	{ id = "up", label = "Up", icon = "chevron-up" },
	{ id = "down", label = "Down", icon = "chevron-down" },
	{ id = "bottom", label = "Bottom", icon = "chevrons-down" },
}

-- The torrent typed for, so a draft never carries over to another.
local editing: string? = nil

local function input(draft: any, key: string, current: string, hint: string, width: number?)
	return ui.input {
		id = "riptide-option-" .. key, width = width or 96,
		value = if draft[key] ~= nil then draft[key] else current,
		placeholder = hint, change = { edit = key, torrent = editing },
	}
end

-- A share limit's mode: global, none, or its own value.
local function mode(draft: any, key: string, current: string): string
	return draft[key .. "_mode"] or (if current == "global" or current == "none" then current else "own")
end

local function limit(draft: any, key: string, current: string, unit: string): any
	local chosen = mode(draft, key, current)
	local own = if current == "global" or current == "none" then "" else current
	local options = table.clone(MODES)
	for index, option in options do
		options[index] = { id = option.id, label = option.label, msg = { edit = key .. "_mode", value = option.id, torrent = editing } }
	end
	return {
		segmented { small = true, selected = chosen, options = options },
		chosen == "own" and input(draft, key, own, unit, 80) or nil,
		chosen == "own" and ui.text { unit, tone = "muted", size = "small" } or nil,
	}
end

local function queue_button(move: any, hashes: any, disabled: boolean): any
	return ui.button {
		move.label, icon = move.icon, small = true, variant = "outline",
		disabled = disabled, msg = { queue = { hashes = hashes, move = move.id } }, to = PROVIDER,
	}
end

-- What a share limit sends: `global`, `none`, or the value typed.
local function chosen(draft: any, key: string, current: string): string
	local picked = mode(draft, key, current)
	if picked ~= "own" then
		return picked
	end
	local value = draft[key]
	if value == nil then
		value = if current == "global" or current == "none" then "" else current
	end
	return value
end

return component {
	title = "Riptide torrent options",
	category = "Data",
	icon = "sliders-horizontal",
	description = "Per-torrent limits, share limits, download order, super seeding, force start and queue moves for Riptide.",
	props = {
		options = "the selected torrent's `options` from app.torrent",
		draft = "what is typed so far, by key",
		target = "the toolbar's selection: { hashes, count, name }",
		name = "the selected torrent's name",
		torrent = "its hash: typing sends { edit, value, torrent }",
	},
	example = {
		options = {
			dl_limit = "", up_limit = "512", ratio = "2", minutes = "global", inactive = "none",
			action = "Default", sequential = false, first_last = true, super_seeding = false,
			force_start = false, queue = 3,
		},
		draft = {},
		target = { hashes = { "0123456789abcdef0123456789abcdef01234567" }, count = 1, name = "Example" },
	},
	build = function(props: Props)
		local o: any, draft: any, target: any = props.options, props.draft or {}, props.target
		editing = props.torrent
		local hashes = target.hashes
		local many = (target.count or 1) > 1
		local function send(fields: any): any
			fields.hashes = hashes
			return { options = fields }
		end
		local function toggle(label: string, key: string, description: string): any
			return switch {
				small = true, on = o[key], label = label, description = description,
				msg = send { [key] = not o[key] }, to = PROVIDER,
			}
		end
		local limits = send {
			dl_limit = if draft.dl_limit ~= nil then draft.dl_limit else (if o.dl_limit == "" then "0" else o.dl_limit),
			up_limit = if draft.up_limit ~= nil then draft.up_limit else (if o.up_limit == "" then "0" else o.up_limit),
		}
		local share = send {
			share = {
				ratio = chosen(draft, "ratio", o.ratio),
				minutes = chosen(draft, "minutes", o.minutes),
				inactive = chosen(draft, "inactive", o.inactive),
				action = draft.action or o.action,
			},
		}
		local actions = table.clone(ACTIONS)
		for index, option in actions do
			actions[index] = { id = option.id, label = option.label, msg = { edit = "action", value = option.id, torrent = editing } }
		end
		local moves: { any } = {}
		for _, move in QUEUE do
			table.insert(moves, queue_button(move, hashes, o.queue == 0))
		end
		local rows: { any } = {
			{ label = "Download", control = { input(draft, "dl_limit", o.dl_limit, "Unlimited"), ui.text { "KiB/s", tone = "muted", size = "small" } } },
			{ label = "Upload", control = { input(draft, "up_limit", o.up_limit, "Unlimited"), ui.text { "KiB/s", tone = "muted", size = "small" } } },
			{ control = { ui.button { "Save limits", small = true, variant = "outline", msg = limits, to = PROVIDER } }, hint = "Empty or 0 is unlimited; the global limits still apply." },
			{ label = "Ratio", control = limit(draft, "ratio", o.ratio, "×") },
			{ label = "Seed time", control = limit(draft, "minutes", o.minutes, "minutes") },
			{ label = "Inactive", control = limit(draft, "inactive", o.inactive, "minutes") },
			{ label = "Then", control = segmented { small = true, selected = draft.action or o.action, options = actions } },
			{
				control = { ui.button { "Save share limits", small = true, variant = "outline", msg = share, to = PROVIDER } },
				hint = "A stop is refused while it could come before a tracker's seeding rule is met.",
			},
			{ label = "Order", control = ui.column {
				gap = "small",
				toggle("Download in order", "sequential", "Pieces from the start, to play while it comes"),
				toggle("First and last pieces first", "first_last", "Lets a player read the file's ends early"),
			} },
			{ label = "Seeding", control = toggle("Super seeding", "super_seeding", "BEP 16: offer each peer pieces no other has") },
			{ label = "Queue", control = ui.column {
				gap = "small",
				toggle("Force start", "force_start", "Run now, past the queue's limits"),
				ui.row {
					gap = "small", align = "center",
					ui.text { if o.queue > 0 then `#{o.queue} in the queue` else "Not queued", tone = "muted", size = "small" },
					table.unpack(moves),
				},
			} },
		}
		return ui.column {
			grow = true, gap = "small", scroll = true,
			style = { padding = { 10, 14 } },
			ui.text {
				if many then `{target.name} · checked rows, shown as {props.name or "the selected one"}` else (props.name or target.name),
				weight = "semibold", truncate = true,
			},
			form_grid { label_width = 88, rows = rows },
		}
	end,
}
