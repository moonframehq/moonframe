-- Editorial film review workshop surface for Studio.
-- Combines built-in `clip-editor` (`review = true`, `markers`, `compare`,
-- `on_moment`, `on_comment`) with Beats and Comments stored in
-- `provider:collections`.

local clip_editor = use "clip-editor"
local segmented = use "segmented"

type Beat = { id: string, title: string, from: number, to: number? }
type CommentItem = { id: string, title: string, status: string?, at: number?, timecode: string?, frame: number? }

type Props = {
	film_title: string,
	cut_label: string,
	subview: string,
	video_path: string?,
	compare_path: string?,
	compare_label: string?,
	beats: { Beat },
	comments: { CommentItem },
	beat_title: string?,
	beat_from: string?,
	media: any,
	pinned_label: string?,
	chat_open: boolean?,
	active_agent_name: string?,
	chat_window: string?,
	records_shared: boolean?,
	error: string?,
}

local function format_time(sec: number?): string
	if not sec then return "0:00" end
	local whole = math.max(0, math.floor(sec))
	local m = whole // 60
	local s = whole % 60
	return string.format("%d:%02d", m, s)
end

local function beats_view(props: Props)
	local rows: { any } = {}
	for _, beat in props.beats do
		local span = if beat.to then `{format_time(beat.from)} – {format_time(beat.to)}` else format_time(beat.from)
		table.insert(rows, ui.row {
			align = "center",
			gap = "small",
			padding = "small",
			style = { background = "card", radius = 8, border = "all" },
			ui.icon { "bookmark", tone = "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { beat.title, weight = "medium", truncate = true },
				ui.text { span, size = "small", tone = "muted", style = { font = "mono" } },
			},
			ui.button {
				"Pin to Director",
				icon = "sparkles",
				small = true,
				variant = "ghost",
				msg = { pin_beat = beat },
			},
			ui.button {
				icon = "trash-2",
				small = true,
				variant = "ghost",
				tooltip = "Remove beat",
				msg = { delete_record = beat.id },
			},
		})
	end
	if #rows == 0 then
		table.insert(rows, ui.text {
			"No beats yet. Add one below so it appears in the player's beat strip.",
			size = "small",
			tone = "muted",
		})
	end
	return ui.column {
		grow = true,
		gap = "small",
		padding = "normal",
		scroll = "y",
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.input {
				id = "studio-beat-title",
				value = props.beat_title or "",
				placeholder = "Beat label (e.g. B02 - The embrace)",
				change = "beat_title",
				submit = "add_beat",
				grow = true,
			},
			ui.input {
				id = "studio-beat-from",
				width = 88,
				value = props.beat_from or "",
				placeholder = "Sec (44)",
				change = "beat_from",
				submit = "add_beat",
			},
			ui.button {
				"Add beat",
				icon = "plus",
				small = true,
				variant = "primary",
				disabled = (props.beat_title or "") == "",
				msg = "add_beat",
			},
		},
		ui.column {
			gap = "small",
			table.unpack(rows),
		},
	}
end

local function comments_view(props: Props)
	local rows: { any } = {}
	for _, note in props.comments do
		local done = note.status == "resolved"
		local where = note.timecode or format_time(note.at)
		local meta = if note.frame then `{where} · Frame {note.frame}` else where
		table.insert(rows, ui.row {
			align = "center",
			gap = "small",
			padding = "small",
			style = { background = "card", radius = 8, border = "all" },
			ui.icon { if done then "check" else "message-circle", tone = if done then "success" else "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { note.title, weight = "medium", wrap = true },
				ui.text { meta, size = "small", tone = "muted", style = { font = "mono" } },
			},
			ui.badge { if done then "Resolved" else "Open", tone = if done then "success" else "warning" },
			ui.button {
				if done then "Reopen" else "Resolve",
				small = true,
				variant = "outline",
				msg = { toggle_comment = note.id, status = if done then "open" else "resolved" },
			},
			ui.button {
				"Pin",
				icon = "sparkles",
				small = true,
				variant = "ghost",
				msg = { pin_comment = note },
			},
		})
	end
	if #rows == 0 then
		table.insert(rows, ui.text {
			"No review comments yet. Press M or Comment in the player to leave a frame-accurate note.",
			size = "small",
			tone = "muted",
		})
	end
	return ui.column {
		grow = true,
		gap = "small",
		padding = "normal",
		scroll = "y",
		table.unpack(rows),
	}
end

return component {
	title = "Studio Film Workshop",
	category = "Studio",
	icon = "film",
	description = "Editorial film review workshop built on clip-editor and collections.",
	props = {
		["film_title"] = "active film title",
		["cut_label"] = "active cut version label",
		["subview"] = "active subview: watch | beats | comments",
		["video_path"] = "local video path for the active cut, if picked",
		["compare_path"] = "optional comparison cut path",
		["compare_label"] = "label for the comparison cut",
		["beats"] = "beat marker records `{ id, title, from, to? }`",
		["comments"] = "review comment records",
		["beat_title"] = "draft beat title",
		["beat_from"] = "draft beat start time in seconds",
		["media"] = "`app.media` provider state",
		["pinned_label"] = "currently pinned live context chip label, if any",
		["chat_open"] = "whether Simple's side chat panel is open",
	},
	example = {
		film_title = "Film Workshop",
		cut_label = "Cut 01",
		subview = "watch",
		beats = {},
		comments = {},
	},

	build = function(props: Props)
		local markers: { { id: string, label: string, from: number, to: number? } } = {}
		for _, beat in props.beats do
			table.insert(markers, { id = beat.id, label = beat.title, from = beat.from, to = beat.to })
		end

		local compare = if props.compare_path and props.compare_path ~= ""
			then { label = props.compare_label or "Previous cut", path = props.compare_path }
			else nil

		local body: any
		if props.subview == "beats" then
			body = beats_view(props)
		elseif props.subview == "comments" then
			body = comments_view(props)
		elseif props.video_path and props.video_path ~= "" then
			body = ui.column {
				grow = true,
				padding = "normal",
				gap = "small",
				clip_editor {
					id = "studio-clip",
					path = props.video_path,
					title = `{props.film_title} · {props.cut_label}`,
					review = true,
					markers = markers,
					compare = compare,
					on_moment = { msg = "moment" },
					on_comment = { msg = "comment" },
					media = props.media,
				},
			}
		else
			body = ui.column {
				grow = true,
				align = "center",
				justify = "center",
				gap = "normal",
				padding = "large",
				ui.icon { "film", tone = "muted" },
				ui.text { "Pick a video file to start reviewing", weight = "semibold" },
				ui.text {
					"Frame stepping, playback speed, beat markers, compare view, and live Director context chips activate once you choose a cut.",
					size = "small",
					tone = "muted",
					wrap = true,
				},
				ui.row {
					gap = "small",
					ui.button { "Choose video…", icon = "folder-open", variant = "primary", msg = "pick_video" },
					ui.button { "Ask Director", icon = "sparkles", variant = "outline", msg = { open_agent = "director" } },
				},
			}
		end

		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				align = "center",
				gap = "small",
				padding = "normal",
				border = "bottom",
				shrink = false,
				ui.icon { "clapperboard", tone = "accent" },
				ui.text { props.film_title, weight = "semibold", truncate = true },
				ui.badge(props.cut_label),
				props.pinned_label and ui.badge { props.pinned_label, tone = "accent" },
				ui.spacer(),
				segmented {
					small = true,
					selected = props.subview,
					event = "subview",
					options = {
						{ id = "watch", label = "Watch" },
						{ id = "beats", label = `Beats ({#props.beats})` },
						{ id = "comments", label = `Comments ({#props.comments})` },
					},
				},
				ui.button { "Add video", icon = "folder-open", small = true, variant = "outline", msg = "pick_video" },
				props.video_path and ui.button {
					if compare then "Change compare" else "Compare cut",
					icon = "columns-2",
					small = true,
					variant = "ghost",
					msg = "pick_compare",
				},
				props.chat_window and ui.button {
					if props.records_shared then "Shared" else "Share records",
					icon = if props.records_shared then "check" else "database",
					small = true,
					variant = "outline",
					msg = if props.records_shared
						then { unshare_records = props.chat_window }
						else { share_records = props.chat_window },
				},
				ui.button {
					if props.chat_open then `{props.active_agent_name or "Director"} open` else "Director",
					icon = "sparkles",
					small = true,
					variant = if props.chat_open then "outline" else "primary",
					msg = { open_agent = "director" },
				},
			},
			props.error and ui.row {
				padding = "small",
				border = "bottom",
				shrink = false,
				ui.text { props.error, size = "small", tone = "danger", wrap = true },
			},
			body,
		}
	end,
}
