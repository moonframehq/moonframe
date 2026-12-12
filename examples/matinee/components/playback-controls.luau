local scrubber = use "scrubber"
local icon_button = use "icon-button"

type Props = {
	panel: any,
	engine: any,
	width: number,
	timeline: number,
	tracks: boolean?,
	fullscreen: boolean?,
	scrubbing: number?,
	stats: any,
}

local function clock(seconds: number): string
	local total = math.max(0, math.floor(seconds))
	local hours, minutes, rest = total // 3600, total // 60 % 60, total % 60
	return if hours > 0 then string.format("%d:%02d:%02d", hours, minutes, rest) else string.format("%d:%02d", minutes, rest)
end

return component {
	title = "Playback Controls",
	category = "Content",
	icon = "play",
	description = "A floating video transport, seek bar, volume and next item countdown.",
	when = "Float over a video with matching panel geometry. Use scrubber for a single timeline.",
	props = {
		panel = "ui.video panel geometry", engine = "published playback state", width = "panel width", timeline = "timeline width in pixels",
		fullscreen = "window fills the screen", tracks = "settings open", scrubbing = "drag position in seconds", stats = "video statistics",
	},
	example = {
		width = 720, timeline = 546, panel = { inset = 12, bottom = 20, height = 118, radius = 16 },
		engine = { file = "Sintel", state = "playing", duration = 888, position = 273 },
	},
	build = function(props: Props)
		local engine: any = props.engine or {}
		local panel: any = props.panel
		local media: any = engine.media or {}
		local video: any = media.video or {}
		local prefs: any = engine.preferences or {}
		local stats: any = props.stats or {}
		local duration = engine.duration or 0
		local position = props.scrubbing or engine.position or 0
		local playing = engine.state == "playing"
		local wide = props.width >= 600
		local file = engine.file and string.match(engine.file, "([^/]+)$")
		local title = engine.error or media.subtitle_error or file or (if engine.state then "Open a video" else "Starting the engine…")
		local chapter = nil
		for i, entry in media.chapters or {} do
			if entry.start <= position then
				chapter = entry.title or `Chapter {i}`
			end
		end
		local facts = if video.codec then `{string.upper(video.codec)}  {video.width}×{video.height}{if video.hdr then " HDR" else ""}` else ""
		local details = if stats.fps then string.format("%.1f fps · %d dropped", stats.fps, engine.dropped or 0) else ""
		return ui.column {
			float = { left = panel.inset, right = panel.inset, bottom = panel.bottom },
			height = panel.height,
			style = { radius = panel.radius, background = "card", padding = { 10, 16 }, gap = 2, clip = true },
			pointer = { panel = true },
			hover = true,
			ui.row {
				align = "center", height = 30, drag = true,
				icon_button { icon = "chevron-left", tooltip = "Library (⌘[)", msg = "back" },
				ui.text { title, weight = "semibold", truncate = true, tone = if engine.error or media.subtitle_error then "danger" else nil },
				wide and chapter and ui.text { chapter, tone = "muted", truncate = true },
				ui.spacer(),
				if engine.countdown then ui.row {
					align = "center",
					ui.button { `Next in {engine.countdown}s`, msg = "next", tooltip = engine.next },
					ui.button { "Cancel", msg = "cancel-next", variant = "ghost" },
				} elseif engine.segment then ui.button {
					`Skip {string.lower(engine.segment.kind)}`, msg = { seek = engine.segment["end"] },
				} elseif engine.resumed and position < engine.resumed + 20 then ui.button {
					"Start over", msg = { seek = 0 }, variant = "ghost",
				} elseif wide then ui.text { facts, class = "time", tooltip = details } else nil,
				icon_button { icon = "folder-open", tooltip = "Open files (⌘O)", msg = "open" },
			},
			ui.row {
				align = "center", height = 24, gap = "none",
				ui.row { width = 71, ui.text { clock(position), class = "time" } },
				scrubber { value = position, max = math.max(duration, 1), width = props.timeline, change = { scrub = true, duration = duration }, hover = true, disabled = duration <= 0 },
				ui.spacer(),
				ui.text { clock(duration), class = "time" },
			},
			ui.row {
				align = "center", height = 38, gap = "small",
				wide and icon_button { icon = if engine.muted then "volume-x" else "volume-2", tooltip = "Mute (⇧⌘M)", msg = "mute" },
				wide and scrubber { value = if engine.muted then 0 else (engine.volume or 1) * 100, max = 100, width = 82, change = { volume = true } },
				ui.spacer(),
				wide and icon_button { icon = "skip-back", tooltip = "Previous chapter (⌘←)", msg = "previous-chapter" },
				icon_button { icon = "chevrons-left", tooltip = "Back 10 s (←)", msg = { skip = -10 } },
				ui.button { icon = if playing then "pause" else "play", tooltip = "Play or pause (Space)", msg = "toggle", variant = "primary" },
				icon_button { icon = "chevrons-right", tooltip = "Forward 10 s (→)", msg = { skip = 10 } },
				wide and icon_button { icon = "skip-forward", tooltip = "Next chapter (⌘→)", msg = "next-chapter", disabled = #(media.chapters or {}) == 0 },
				engine.next and icon_button { icon = "list-end", tooltip = `Next · {engine.next}`, msg = "next" },
				ui.spacer(),
				wide and ui.button { `{prefs.speed or 1}×`, msg = "tracks", variant = "ghost", tooltip = "Playback speed" },
				icon_button { icon = "sliders-horizontal", tooltip = "Playback settings (⇧⌘T)", msg = "tracks", active = props.tracks },
				wide and icon_button { icon = "picture-in-picture-2", tooltip = "Floating player (⌃⌘P)", msg = "mini" },
				icon_button { icon = if props.fullscreen then "minimize" else "maximize", tooltip = "Fullscreen (⌃⌘F)", msg = "fullscreen" },
			},
		}
	end,
}
