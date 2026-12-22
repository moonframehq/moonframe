-- Two of the toolbar's dialogs: moving the selection in the download queue
-- (`queue`), and the queue's limits with the global share limits
-- (`queueing`, from Settings). Every change goes to the provider from the
-- button clicked; typing goes to the drawing mod as { edit = key, value }.

local dialog = use "dialog"
local form_grid = use "form-grid"
local segmented = use "segmented"
local switch = use "switch"

local PROVIDER = "provider:torrent"

type Props = { panel: any, data: any, subject: string? }

local MOVES = {
	{ id = "top", label = "To the top", icon = "chevrons-up" },
	{ id = "up", label = "Up", icon = "chevron-up" },
	{ id = "down", label = "Down", icon = "chevron-down" },
	{ id = "bottom", label = "To the bottom", icon = "chevrons-down" },
}

local function button(move: any, hashes: any): any
	return ui.button {
		move.label, icon = move.icon, small = true, variant = "outline",
		msg = { queue = { hashes = hashes, move = move.id } }, to = PROVIDER,
	}
end

local function moves(hashes: any)
	local buttons: { any } = {}
	for _, move in MOVES do
		table.insert(buttons, button(move, hashes))
	end
	return ui.column {
		gap = "normal",
		ui.text { "Only unfinished torrents are queued, while queueing is on in Settings. Several move together, in their order.", tone = "muted" },
		ui.row { gap = "small", table.unpack(buttons) },
	}
end

local function field(draft: any, current: any, key: string, width: number?)
	local value = draft[key]
	if value == nil then
		value = if current[key] == nil then "" else tostring(current[key])
	end
	return ui.input { id = "riptide-queueing-" .. key, width = width or 72, value = value, change = { edit = key } }
end

-- A switch's state: as typed in the draft, else as saved.
local function on(draft: any, current: any, key: string): boolean
	if draft[key] ~= nil then
		return draft[key]
	end
	return current[key] == true
end

local function settings(draft: any, current: any)
	local function flip(label: string, key: string, description: string?)
		return switch { small = true, label = label, description = description, on = on(draft, current, key), msg = { edit = key, value = not on(draft, current, key) } }
	end
	local function unit(text: string)
		return ui.text { text, tone = "muted", size = "small" }
	end
	local changes = {}
	for key, value in draft do
		changes[key] = value
	end
	local action = draft.max_ratio_act or current.max_ratio_act or "Stop"
	local rows: { any } = {
		{ label = "Queue", control = flip("Queueing", "queueing_enabled", "Run only so many torrents at once; the rest wait their turn") },
		{ label = "At once", control = {
			field(draft, current, "max_active_downloads"), unit("downloading"),
			field(draft, current, "max_active_uploads"), unit("seeding"),
			field(draft, current, "max_active_torrents"), unit("in all"),
		}, hint = "-1 for no limit." },
		{ label = "Slow ones", control = flip("Don't count slow torrents", "dont_count_slow_torrents") },
		{ label = "Slow is", control = {
			field(draft, current, "slow_torrent_dl_rate_threshold"), unit("KiB/s down"),
			field(draft, current, "slow_torrent_ul_rate_threshold"), unit("KiB/s up"),
			field(draft, current, "slow_torrent_inactive_timer"), unit("s"),
		} },
		{ label = "Ratio", control = { flip("Limit", "max_ratio_enabled"), field(draft, current, "max_ratio"), unit("×") } },
		{ label = "Seed time", control = { flip("Limit", "max_seeding_time_enabled"), field(draft, current, "max_seeding_time"), unit("minutes") } },
		{ label = "Inactive", control = { flip("Limit", "max_inactive_seeding_time_enabled"), field(draft, current, "max_inactive_seeding_time"), unit("minutes") } },
		{ label = "Then", control = segmented {
			small = true, selected = action,
			options = {
				{ id = "Stop", label = "Stop", msg = { edit = "max_ratio_act", value = "Stop" } },
				{ id = "EnableSuperSeeding", label = "Super seed", msg = { edit = "max_ratio_act", value = "EnableSuperSeeding" } },
			},
		}, hint = "A stop is refused while it could come before a tracker's seeding rule is met. Riptide never removes torrents on its own." },
		{ control = { ui.button { "Save", small = true, variant = "primary", msg = { queueing = changes }, to = PROVIDER } } },
	}
	return form_grid { label_width = 96, rows = rows }
end

return component {
	title = "Riptide queue",
	category = "Data",
	icon = "list-ordered",
	description = "Queue moves for the selection, and the queue's limits with the global share limits, for Riptide.",
	props = { panel = "the open dialog (`queue` or `queueing`) and its draft", data = "the torrent provider", subject = "the selection's name" },
	example = {
		panel = { kind = "queueing", draft = {} },
		data = { queueing = { queueing_enabled = true, max_active_downloads = 3, max_active_uploads = 3, max_active_torrents = 5, max_ratio = 2, max_ratio_act = "Stop" } },
	},
	build = function(props: Props)
		local panel = props.panel
		local queueing = panel.kind == "queueing"
		local body
		if queueing then
			body = if props.data.queueing then settings(panel.draft, props.data.queueing) else ui.text { "Reading the settings…", tone = "muted" }
		else
			body = moves(panel.hashes)
		end
		return dialog {
			open = true, dismiss = "close-panel",
			title = if queueing then "Queue and share limits" else "Move in the queue",
			subtitle = props.subject, size = "large",
			body,
			props.data.action_error and ui.text { props.data.action_error, tone = "danger", size = "small" } or nil,
		}
	end,
}
