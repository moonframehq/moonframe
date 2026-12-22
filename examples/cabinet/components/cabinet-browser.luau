local cabinet_operations = use "cabinet-operations"
local cabinet_list = use "cabinet-list"
local cabinet_views = use "cabinet-views"
local cabinet_error = use "cabinet-error"
local cabinet_quicklook = use "cabinet-quicklook"
local cabinet_modal = use "cabinet-modal"
local cabinet_shelf = use "cabinet-shelf"
local player_transport = use "player-transport"

local play = ui.declare_action {
	action = "desktop.play", id = "selection", effects = { "send" },
	available = function(ready: boolean): (boolean, "available" | "unavailable")
		return ready, if ready then "available" else "unavailable"
	end,
}

local function playback_bar(state: any, playable: boolean, narrow: boolean): Child
	local active = state.playing
	local t = state.transport
	if t and (t.state == "playing" or t.state == "paused") then
		local controls = player_transport {
			version = t.version,
			state = t.state,
			position = t.position,
			duration = t.duration,
			sample_rate = t.sample_rate,
			title = if active then active.name else nil,
			code = t.code,
			commands = t.commands,
			compact = not narrow,
			detached = state.detached == true,
			hidden = state.transport_hidden == true,
			pause_msg = { action = "desktop.transport", command = "pause" },
			resume_msg = { action = "desktop.transport", command = "resume" },
			seek_msg = { action = "desktop.transport", command = "seek" },
			seek_back_msg = { action = "desktop.transport", command = "step-back" },
			seek_forward_msg = { action = "desktop.transport", command = "step-forward" },
			stop_msg = { action = "desktop.transport", command = "stop" },
			detach_msg = { action = "desktop.detach" },
			toggle_visibility_msg = { action = "desktop.transport", command = "visibility" },
		}
		if narrow then
			return ui.column {
				width = 356, shrink = false, height = if state.transport_hidden then 100 else 156,
				controls,
			}
		end
		return controls
	end
	local busy = active and active.busy
	local status = if playable then "Ready to play" else "Select one WAV file"
	if active then
		local labels: { [string]: string } = {
			starting = "Connecting…", accepted = "Starting…", running = "Playing",
			cancelled = "Stopped", completed = "Finished", unknown = "Player disconnected",
			failed = "Playback failed" .. (if active.code then " (" .. tostring(active.code) .. ")" else ""),
		}
		status = (if busy and active.stopping then "Stopping…" else labels[active.state] or "Unavailable") .. " · " .. active.name
	end
	return ui.row {
		align = "center", gap = "small", width = if narrow then 356 else nil, style = { padding = { 5, 12 } },
		ui.text { status, size = "small", tone = "muted", truncate = true },
		ui.spacer(),
		if busy then ui.button {
			"Stop", small = true, variant = "outline", msg = { action = "desktop.cancel", id = "selection" },
			disabled = not active.op or active.stopping == true,
		} else play.button(playable, ui.button { "Play with Player", icon = "play", small = true, variant = "outline" }),
	}
end

return component {
	title = "Cabinet Browser",
	category = "Data",
	icon = "folder",
	description = "Folder contents, transfers and preview controls.",
	when = "Browsing a directory.",
	props = { state = "active browser", fs = "filesystem snapshot", entries = "visible rows", count = "selection size", ancestors = "parent columns" },
	example = { state = { current = "/", mode = "list", filter = "", selection = {} }, entries = {}, count = 0 },
	build = function(props: any)
		local state = props.state
		local app = props
		local fs = app.fs
		local current = fs and fs.path or state.current
		local dirs = fs and fs.directories or {}
		local dir = dirs[current]
		local preview = fs and fs.preview
		if preview and preview.path ~= state.selected then preview = nil end

		local operations = if fs and (fs.operation or fs.chooser) then cabinet_operations {
			job = fs.operation, choice = fs.chooser, details = state.details,
		} else nil
		-- Keep every control reachable beside the sidebar in a narrow window.
		local narrow = app.window ~= nil and app.window.width ~= nil and app.window.width < 1000
		local playback = if state.playback then playback_bar(state, props.playable == true and not (dir and dir.error), narrow) else nil
		if dir and dir.error then
			return ui.column {
				grow = true,
				gap = "none",
				playback,
				operations,
				ui.column {
					grow = true,
					justify = "center",
					align = "center",
					padding = "large",
					gap = "small",
					ui.icon { "folder-x", size = "large", tone = "muted" },
					ui.text { "Cannot open folder", weight = "semibold" },
					ui.text { tostring(dir.error), size = "small", tone = "muted" },
					ui.button { "Go Up", icon = "arrow-up", small = true, variant = "outline", msg = "up" },
				},
			}
		end

		local visible = if not state.pending and dir then dir.entries or {} else props.entries
		local empty_msg = if state.pending then "Loading…" elseif state.filter ~= "" then "No matching items" else "Empty folder"
		local sel_count = props.count
		local content = if state.mode == "list" then cabinet_list {
			entries = visible,
			listing = state.listing,
			index = state.index,
			selected = state.selected,
			selection = state.selection,
			selection_count = sel_count,
			context_path = state.context_path,
			reveal = state.scroll or state.reveal,
			sort = state.sort,
			descending = state.descending,
			empty = empty_msg,
		} else cabinet_views {
			state = state, fs = fs, listing = visible, empty = empty_msg, count = sel_count,
			ancestors = props.ancestors,
			preview = preview, width = app.window and app.window.width,
		}

		local overlays: { any } = {}
		if state.quicklook and preview then
			local idx = state.index or 1
			table.insert(overlays, cabinet_quicklook {
				preview = preview,
				image = fs.thumbnails and fs.thumbnails[preview.path],
				position = tostring(idx) .. " of " .. tostring(#visible),
			})
		end
		if state.modal then
			table.insert(overlays, cabinet_modal {
				kind = state.modal,
				suggestions = fs and fs.suggestions,
				value = state.modal_value,
				target_name = state.modal_target_name,
			})
		end

		local banner_el = if fs and fs.error and fs.error ~= "" then cabinet_error { message = tostring(fs.error) } else nil
		local shelf_el: Child = nil
		if state.shelf_open then
			shelf_el = cabinet_shelf {
				items = state.shelf,
				selected_count = props.count,
				current = state.current,
			}
		end

		return ui.column {
			grow = true,
			gap = "none",
			drop = { external_drop = true }, accept = { drop_background = true },
			banner_el,
			playback,
			operations,
			content,
			shelf_el,
			table.unpack(overlays),
		}
	end,
}
