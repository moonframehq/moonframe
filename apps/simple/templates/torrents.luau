-- A deterministic, offline model. Only the separate Downloads activity talks
-- to a server. Nothing runs between clicks or while the window is hidden.
local progress = use "progress"
local segmented = use "segmented"
local slider = use "slider"

local filters = { { label = "All" }, { label = "Downloading" }, { label = "Seeding" }, { label = "Paused" } }
local function status(row: any): string
	if row.paused then return "Paused" end
	return if row.got == row.size then "Seeding" else "Downloading"
end

local function initial(): any
	return { rate = 8, filter = "All", seconds = 0, files = {
		{ title = "Lunar survey tiles", size = 1024, got = 210, sent = 0, peers = 12, tracker = "Online" },
		{ title = "City bus schedules", size = 128, got = 96, sent = 0, peers = 3, tracker = "Retrying" },
		{ title = "Field recordings", size = 256, got = 256, sent = 210, peers = 5, tracker = "Online" },
	} }
end

return mod<<any>> {
	tab = { title = "Transfers", icon = "arrow-down-up", props = { chat = "right", width = 340 } },
	agents = true,
	init = function(previous)
		if not previous or not previous.files then return initial() end
		previous.filter = previous.filter or "All"
		previous.seconds = previous.seconds or 0
		return previous
	end,
	update = function(state, msg)
		if type(msg) ~= "table" then return end
		if msg.rate then state.rate = msg.value
		elseif msg.select then state.filter = msg.select
		elseif msg.reset then return initial()
		elseif msg.pause and state.files[msg.pause] then
			local row = state.files[msg.pause]
			row.paused = not row.paused
		elseif msg.advance then
			state.seconds += 10
			for _, file in state.files do
				if file.paused then continue end
				local downloaded = math.min(file.size - file.got, state.rate * 10)
				file.got += downloaded
				file.sent += state.rate * 10 - downloaded
			end
		end
	end,
	view = function(state)
		local rows: { any } = {}
		local down, up = 0, 0
		for i, file in state.files do
			local phase = status(file)
			if phase == "Downloading" then down += state.rate end
			if phase == "Seeding" then up += state.rate end
			if state.filter ~= "All" and phase ~= state.filter then continue end
			table.insert(rows, ui.column { gap = "small",
				ui.row { align = "center", ui.text { file.title, weight = "medium", truncate = true }, ui.spacer(),
					ui.button {
						if file.paused then "Resume" else "Pause", small = true, msg = { pause = i },
						accessibility_label = (if file.paused then "Resume " else "Pause ") .. file.title,
					} },
				progress { label = phase, value = file.got / file.size, detail = `{file.got} / {file.size} MB`, width = 300 },
				ui.text { string.format("Uploaded %d MB · Ratio %.2f", file.sent, file.sent / math.max(1, file.got)), tone = "muted" },
				file.peers and ui.text { `{file.peers} sample peers · Tracker {file.tracker}`, tone = "muted", size = "small" },
			})
		end
		return ui.column { grow = true, scroll = true, padding = "large", gap = "large",
			ui.text { "Transfer simulator · Demo data", size = "title", weight = "semibold" },
			ui.text { `All transfers · ↓ {down} MB/s  ↑ {up} MB/s · {state.seconds}s elapsed`, tone = "muted", wrap = true },
			slider { label = "Rate per active transfer", min = 1, max = 30, step = 1, value = state.rate, width = 300, unit = " MB/s", change = { rate = true } },
			ui.row { gap = "normal", ui.button { "Simulate 10 seconds", msg = { advance = true } },
				ui.button { "Reset simulation", variant = "ghost", msg = { reset = true } } },
			ui.row { scroll = "x", segmented { selected = state.filter, options = filters } },
			#rows == 0 and ui.text { "No transfers in this group", tone = "muted" },
			table.unpack(rows),
		}
	end,
}
