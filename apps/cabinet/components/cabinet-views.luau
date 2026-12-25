local cabinet_icons = use "cabinet-icons"
local cabinet_columns = use "cabinet-columns"
local cabinet_gallery = use "cabinet-gallery"

return component {
	title = "Cabinet Views",
	category = "Data",
	icon = "folder",
	description = "The active Cabinet view and its visible rows.",
	when = "Browsing a folder.",
	props = { state = "browser state", listing = "visible entries", ancestors = "ancestor paths", fs = "filesystem snapshot", count = "selection size", width = "window width", empty = "empty message", preview = "active preview" },
	example = { state = { mode = "icons", current = "/", tile_size = 96, selection = {} }, listing = {}, count = 0, empty = "Empty folder" },
	build = function(props: any)
		local state = props.state
		local fs = props.fs
		local current = state.current
		local dirs = fs and fs.directories or {}
		local visible = props.listing
		local empty_msg = props.empty
		local preview = props.preview
		local content

		local sel_count = props.count
		if state.mode == "icons" then
			local win_w = props.width or 1200
			content = cabinet_icons {
				entries = visible,
				thumbnails = (fs and fs.thumbnails) or {},
				covers = fs and fs.covers,
				scrub = state.scrub,
				selected = state.selected,
				selection = state.selection,
				selection_count = sel_count,
				context_path = state.context_path,
				reveal = state.reveal, scroll = state.scroll,
				tile_size = state.tile_size,
				pane_width = math.max(320, win_w - 236 - (if state.tool then 380 elseif state.inspector then 280 else 0)),
				empty = empty_msg,
			}
		elseif state.mode == "columns" then
			local chain = {}
			local ancestors = props.ancestors
			for i, anc in ancestors do
				local next_child = if i < #ancestors then ancestors[i + 1] else current
				local anc_dir = dirs[anc]
				table.insert(chain, {
					path = anc,
					active_child = next_child,
					is_active = false,
					loading = anc_dir == nil or anc_dir.loading == true,
					entries = (anc_dir and anc_dir.entries) or {},
				})
			end
			table.insert(chain, {
				path = current,
				active_child = state.selected,
				is_active = true,
				loading = state.pending,
				selection = state.selection,
				entries = visible,
			})
			local selected_is_dir = state.selected_entry ~= nil and state.selected_entry.dir == true and state.selected ~= nil and state.selected ~= current
			if selected_is_dir and state.selected then
				local child_dir = dirs[state.selected]
				table.insert(chain, {
					path = state.selected,
					active_child = nil,
					is_active = false,
					loading = child_dir == nil or child_dir.loading == true,
					entries = (child_dir and child_dir.entries) or {},
				})
			end
			content = cabinet_columns {
				chain = chain,
				image = preview and fs and fs.thumbnails and fs.thumbnails[preview.path],
				reveal = state.scroll or state.reveal,
				context_path = state.context_path,
				selection_count = sel_count,
				preview = if selected_is_dir then nil else preview,
			}
		elseif state.mode == "gallery" then
			content = cabinet_gallery {
				entries = visible,
				thumbnails = (fs and fs.thumbnails) or {},
				covers = fs and fs.covers,
				selected = state.selected,
				selection = state.selection,
				selection_count = sel_count,
				context_path = state.context_path,
				preview = preview,
				index = state.index,
				reveal = state.reveal, scroll = state.scroll,
				offset = state.strip,
				width = props.width,
				empty = empty_msg,
			}
		end

		return content
	end,
}
