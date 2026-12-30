-- The picture viewport of `clip-editor`: live video, poster, held still with
-- drag-to-circle annotation, side-by-side comparison still, or setup notice.
-- Stateless: every user action sends its message up to `clip-editor`.

local clip_notice = use "clip-notice"

type Mark = { x: number, y: number, width: number, height: number }
type Still = { path: string, at: number, file: string?, width: number?, height: number?, duration: number?, error: string? }

type Props = {
	id: string?,
	title: string?,
	width: number,
	height: number,
	ready: boolean,
	active: boolean,
	playing: boolean,
	at: number,
	media: any,
	poster: Still?,
	trouble: string?,
	install: any?,
	wants: string?,
	later: boolean?,
	holding: boolean,
	held: Still?,
	mark: Mark?,
	words: string?,
	comparing: boolean?,
	compare_label: string?,
	compare_still: Still?,
}

local function clock(seconds: number): string
	local whole = math.max(0, math.floor(seconds + 0.001))
	return string.format("%d:%02d", whole // 60, whole % 60)
end

-- A ring two pixels thick, over the picture.
local function ring(mark: Mark): Element
	return ui.column {
		class = "clip-editor-ring",
		area = { left = mark.x, top = mark.y, width = mark.width, height = mark.height },
		ui.column { class = "clip-editor-ring", grow = true },
	}
end

local function choose(path: string): Element
	return clip_notice {
		icon = "film", title = `Open “{string.match(path, "([^/]+)$") or path}”?`,
		message = "It isn't a file you gave this app. Pick it to use it here.",
		actions = { { label = "Choose the file…", icon = "folder", msg = "choose" } },
	}
end

local function offer(later: boolean?): Element
	if later then
		return clip_notice { message = "This video needs FFmpeg", actions = { { label = "Install it", msg = "install" } } }
	end
	return clip_notice {
		icon = "film", title = "Videos need FFmpeg", message = "A free video tool. It isn't on this Mac yet.",
		actions = { { label = "Install FFmpeg", icon = "download", msg = "install" }, { label = "Not now", msg = "later" } },
	}
end

local function tag(label: string): Element
	return ui.row {
		class = "clip-stage-tag",
		float = { left = 8, top = 8 },
		shrink = false,
		ui.text { label, size = "small", truncate = true },
	}
end

local function live_or_poster(props: Props, w: number, h: number): Element
	local media = props.media
	local poster = props.poster
	if props.active and not props.trouble then
		return ui.video {
			id = props.id or "clip", source = (media and media.ring) or "", color = (media and media.color) or "rec709",
			width = w, height = h, filter = "linear",
			-- Said while it plays: a video nobody sees stops.
			stats = if props.playing then { alive = true, at = props.at } else nil,
		}
	end
	local file = poster and poster.file
	return ui.column {
		grow = true, gap = "none", msg = if props.ready then { toggle = true } else nil,
		if file and not props.trouble then ui.image { file, width = w, height = h, fit = "contain" } else clip_notice { message = props.trouble, icon = if props.trouble then "film" else nil },
		props.ready and ui.row {
			float = "fill", align = "center", justify = "center",
			ui.row { class = "clip-editor-start", width = 48, height = 48, align = "center", justify = "center", ui.icon "play" },
		},
	}
end

return component {
	title = "Clip Stage",
	category = "Data",
	icon = "film",
	description = "The video frame of `clip-editor`: live playback, poster, draw-to-circle note overlay, or side-by-side comparison still.",
	when = "Inside `clip-editor` only.",
	props = {
		["width"] = "stage width in pixels",
		["height"] = "stage height in pixels",
		["ready"] = "whether the cut is ready to play",
		["active"] = "whether the media provider is playing this editor's cut",
		["playing"] = "whether playback is running",
		["at"] = "playhead position in seconds",
	},
	styles = {
		[".clip-stage-tag"] = { background = "#000000aa", color = "#ffffff", radius = 6, padding = { 2, 8 } },
		[".clip-stage-divider"] = { background = "border" },
	},
	example = {
		width = 320, height = 180, ready = false, active = false, playing = false, at = 0,
		holding = false, trouble = "Preview",
	},

	build = function(props: Props)
		local width, height = props.width, props.height
		local picture: Element
		if props.install then
			picture = offer(props.later)
		elseif props.wants then
			picture = choose(props.wants)
		elseif props.holding then
			local held = props.held
			picture = ui.column {
				grow = true, gap = "none", cursor = "crosshair", pointer = { draw = true },
				if held and held.file
					then ui.image { held.file, width = width, height = height, fit = "contain", overlay = { props.mark and ring(props.mark) } }
					else clip_notice { message = (held and held.error) or "Holding the picture…" },
			}
		elseif props.comparing and props.compare_label then
			local half = math.max(120, math.floor((width - 1) / 2))
			local comp = props.compare_still
			local right: Element = ui.column {
				width = half, height = height, shrink = false, gap = "none", style = { clip = true },
				if comp and comp.file
					then ui.image { comp.file, width = half, height = height, fit = "contain" }
					else clip_notice { message = (comp and comp.error) or "Loading comparison…" },
				tag(props.compare_label),
			}
			local left: Element = ui.column {
				width = half, height = height, shrink = false, gap = "none", style = { clip = true },
				live_or_poster(props, half, height),
				tag(props.title or "Current"),
			}
			picture = ui.row {
				width = width, height = height, gap = "none", align = "stretch",
				left,
				ui.column { class = "clip-stage-divider", width = 1, height = height, shrink = false },
				right,
			}
		else
			picture = live_or_poster(props, width, height)
		end

		local frame = ui.row {
			shrink = false, justify = "center",
			ui.column {
				class = if props.install or props.wants then "clip-editor-offer" else "clip-editor-frame",
				width = width, height = height, shrink = false, gap = "none", style = { clip = true },
				picture,
			},
		}
		if not props.holding then
			return frame
		end
		local words = props.words or ""
		return ui.column {
			shrink = false, gap = "normal",
			frame,
			ui.row {
				shrink = false, align = "center", gap = "small",
				ui.input {
					id = "note", value = words, grow = true, focus = true,
					placeholder = if props.mark then `What should change at {clock(props.at)}?` else "Drag on the picture to circle something, then say what should change",
					change = { typed = true }, submit = "add",
				},
				ui.button { "Add note", small = true, variant = "primary", msg = "add", disabled = string.match(words, "%S") == nil },
				ui.button { "Cancel", small = true, variant = "ghost", msg = "watch" },
			},
		}
	end,
}
