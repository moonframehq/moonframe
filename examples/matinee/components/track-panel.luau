-- Sound and subtitle tracks, in a panel beside the picture: a popover menu
-- would open under `ui.video`'s native view, which lies above the window's
-- drawing, so the picture makes room instead.

type Track = {
	index: number,
	codec: string?,
	language: string?,
	title: string?,
	channels: number?,
	default: boolean?,
	forced: boolean?,
	drawable: boolean?,
}

type Props = {
	tracks: any,
	chosen: any,
	close: any,
	media: any,
	preferences: any,
	position: number?,
}

local LANGUAGES: { [string]: string } = {
	ara = "Arabic", chi = "Chinese", zho = "Chinese", dan = "Danish", dut = "Dutch", nld = "Dutch",
	eng = "English", fin = "Finnish", fre = "French", fra = "French", ger = "German", deu = "German",
	gre = "Greek", ell = "Greek", heb = "Hebrew", hin = "Hindi", ita = "Italian", jpn = "Japanese",
	kor = "Korean", nor = "Norwegian", pol = "Polish", por = "Portuguese", rus = "Russian",
	spa = "Spanish", swe = "Swedish", tur = "Turkish", ukr = "Ukrainian",
}

local CODECS: { [string]: string } = {
	subrip = "SRT", srt = "SRT", ass = "ASS", ssa = "SSA", webvtt = "WebVTT", mov_text = "Text",
	hdmv_pgs_subtitle = "PGS", dvd_subtitle = "VobSub", dvb_subtitle = "DVB",
	aac = "AAC", ac3 = "Dolby Digital", eac3 = "Dolby Digital Plus", truehd = "Dolby TrueHD",
	dts = "DTS", flac = "FLAC", opus = "Opus", mp3 = "MP3", pcm_s16le = "PCM", pcm_s24le = "PCM",
}

local CHANNELS: { [number]: string } = { [1] = "Mono", [2] = "Stereo", [6] = "5.1", [8] = "7.1" }

local function label(track: Track, number: number): string
	local language = track.language and (LANGUAGES[track.language] or track.language)
	local name = track.title or language or `Track {number}`
	if track.title and language and not string.find(track.title, language, 1, true) then
		name = `{name} ({language})`
	end
	return name
end

local function detail(track: Track, sound: boolean): string
	local codec = track.codec or ""
	local parts = { CODECS[codec] or string.upper(codec) }
	if sound and track.channels then
		table.insert(parts, CHANNELS[track.channels] or `{track.channels} ch`)
	end
	if track.forced then
		table.insert(parts, "Forced")
	end
	if not sound and track.drawable == false then
		table.insert(parts, "not drawn yet")
	end
	return table.concat(parts, " · ")
end

local function row(text: string, sub: string?, chosen: boolean, msg: any, disabled: boolean?)
	return ui.row {
		shrink = false,
		class = if chosen then "track-panel-row track-panel-chosen" else "track-panel-row",
		align = "center",
		msg = if disabled then nil else msg,
		ui.column {
			grow = true,
			gap = "none",
			ui.text { text, tone = if disabled then "muted" else nil, truncate = true },
			sub and sub ~= "" and ui.text { sub, class = "track-panel-detail" },
		},
		chosen and ui.icon { name = "check", size = "small" },
	}
end

local function setting(label: string, key: string, value: number, step: number, unit: string, min: number, max: number)
	local function button(text: string, by: number)
		local next_value = math.round((value + by) * 100) / 100
		return ui.button {
			text, variant = "ghost", disabled = next_value < min or next_value > max,
			msg = { preferences = { [key] = next_value } },
		}
	end
	return ui.row {
		align = "center", shrink = false,
		ui.text { label }, ui.spacer(),
		button("−", -step), ui.text { `{value}{unit}`, weight = "semibold" }, button("+", step),
	}
end

local function languages(key: string, current: string, tracks: { Track })
	local options = { "" }
	if key == "subtitles" then
		table.insert(options, "off")
	end
	for _, track in tracks do
		if track.language and not table.find(options, track.language) then
			table.insert(options, track.language)
		end
	end
	if not table.find(options, current) then
		table.insert(options, current)
	end
	local index = table.find(options, current) or 1
	local label = if current == "" then "Auto" elseif current == "off" then "Off" else LANGUAGES[current] or current
	return ui.row {
		align = "center", shrink = false,
		ui.text { if key == "audio" then "Default audio" else "Default subtitles" },
		ui.spacer(),
		ui.button {
			label, variant = "ghost", icon = "repeat", tooltip = "Cycle language for the next video",
			msg = { preferences = { [key] = options[index % #options + 1] } },
		},
	}
end

return component {
	title = "Track Panel",
	category = "Content",
	icon = "list",
	description = "A player's sound and subtitle tracks, the chosen ones checked.",
	when = "Choosing a film's audio language or subtitles beside the picture in Matinee. For a menu over other content use `dropdown`.",
	props = {
		tracks = "{ audio = { Track }, subtitles = { Track } } as the engine lists them: index, codec, language, title, channels, default, forced, drawable",
		chosen = "{ audio = index?, subtitles = index? }",
		media = "file metadata, chapters and external subtitle paths",
		preferences = "speed, sync, language and autoplay defaults",
		position = "current time in seconds",
		close = "message the close button sends",
	},
	styles = {
		[".track-panel"] = { width = 300, padding = 12, gap = 6, background = "card", border = "left", border_color = "border" },
		[".track-panel-heading"] = { size = "small", weight = "semibold", color = "muted-foreground", padding = { 8, 8, 2, 8 } },
		[".track-panel-row"] = { padding = { 6, 8 }, gap = 8, radius = 8 },
		[".track-panel-row:hover"] = { background = "list-hover" },
		[".track-panel-chosen"] = { background = "list-active" },
		[".track-panel-detail"] = { size = "small", color = "muted-foreground" },
	},
	example = {
		tracks = {
			audio = {
				{ index = 1, codec = "eac3", language = "eng", channels = 6, default = true },
				{ index = 2, codec = "aac", language = "fre", title = "Français", channels = 2 },
			},
			subtitles = {
				{ index = 3, codec = "subrip", language = "eng", drawable = true },
				{ index = 4, codec = "hdmv_pgs_subtitle", language = "fre", drawable = false },
			},
		},
		chosen = { audio = 1, subtitles = 3 },
	},
	build = function(props: Props)
		local tracks: any = props.tracks or {}
		local chosen: any = props.chosen or {}
		local prefs: any = props.preferences or {}
		local media: any = props.media or {}
		local rows: { any } = {
			ui.row {
				align = "center",
				ui.text { "Playback", weight = "semibold" },
				ui.spacer(),
				props.close and ui.button { "Done", msg = props.close, variant = "ghost" },
			},
			setting("Speed", "speed", prefs.speed or 1, 0.25, "×", 0.5, 3),
			ui.row {
				align = "center", shrink = false,
				ui.text { "Autoplay next" }, ui.spacer(),
				ui.button { if prefs.autoplay then "On" else "Off", variant = "ghost", msg = { preferences = { autoplay = not prefs.autoplay } } },
			},
			ui.text { "Audio", class = "track-panel-heading" },
		}
		for number, track: Track in tracks.audio or {} do
			table.insert(rows, row(label(track, number), detail(track, true), chosen.audio == track.index, { audio = track.index }))
		end
		if #(tracks.audio or {}) == 0 then
			table.insert(rows, ui.text { "No sound", class = "track-panel-detail" })
		end
		table.insert(rows, ui.text { "Subtitles", class = "track-panel-heading" })
		table.insert(rows, row("Off", nil, chosen.subtitles == nil and chosen.external == nil, { subtitles = -1 }))
		for number, track: Track in tracks.subtitles or {} do
			table.insert(
				rows,
				row(label(track, number), detail(track, false), chosen.subtitles == track.index, { subtitles = track.index }, track.drawable == false)
			)
		end
		for _, path in media.external or {} do
			table.insert(rows, row(string.match(path, "([^/]+)$") or path, "External", chosen.external == path, { external = path }))
		end
		table.insert(rows, ui.button { "Add subtitles…", msg = "import", icon = "plus", variant = "ghost" })
		table.insert(rows, setting("Text size", "scale", prefs.scale or 1, 0.1, "×", 0.5, 2))
		table.insert(rows, setting("Subtitle delay", "delay", prefs.delay or 0, 0.1, "s", -10, 10))
		table.insert(rows, setting("Audio delay", "audio_delay", prefs.audio_delay or 0, 0.05, "s", -0.5, 0.5))
		table.insert(rows, ui.button { "Reset timing", variant = "ghost", msg = { preferences = { delay = 0, audio_delay = 0 } } })
		table.insert(rows, ui.text { "For the next video", class = "track-panel-heading" })
		table.insert(rows, languages("audio", prefs.audio or "", tracks.audio or {}))
		table.insert(rows, languages("subtitles", prefs.subtitles or "", tracks.subtitles or {}))
		if #(media.chapters or {}) > 0 then
			table.insert(rows, ui.text { "Chapters", class = "track-panel-heading" })
			for i, chapter in media.chapters do
				local next_chapter = media.chapters[i + 1]
				local at = props.position or 0
				local active = at >= chapter.start and (not next_chapter or at < next_chapter.start)
				local time = string.format("%d:%02d", chapter.start // 60, math.floor(chapter.start % 60))
				table.insert(rows, row(chapter.title or `Chapter {i}`, time, active, { seek = chapter.start }))
			end
		end
		return ui.column { class = "track-panel", scroll = true, gap = "small", table.unpack(rows) }
	end,
}
