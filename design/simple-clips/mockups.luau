-- Mockups for: a clip in Simple. It starts as the small chat; asking about a
-- video grows the window, the video and a small editor beside the chat.
-- Draw them with Simple's look: copy apps/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE`. The flat
-- colours are where a picture goes: `mockup render` draws none.
local chat_box = use "chat-box"
local chat_prompt = use "chat-prompt"
local icon_button = use "icon-button"

local W, H, CHAT = 1180, 720, 330
local F = { "#ff00ff", "#00ff00", "#00ffff", "#ffff00", "#0000ff" }

local function small(words: string): any
	return ui.text { words, size = "small", tone = "muted", wrap = true }
end
local function quiet(words: string): any
	return ui.text { words, size = "small", tone = "muted", style = { padding = { 2, 5 } } }
end
local function light(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 6 } }
end
local function bar(title: string?): any
	return ui.row {
		class = "simple-bar", height = 40, shrink = false, align = "center",
		ui.row { width = 76, shrink = false, style = { gap = 8 }, light "#ff5f57", light "#febc2e", light "#28c840" },
		ui.spacer(),
		title and ui.text { title, size = "small", tone = "muted", truncate = true },
		ui.spacer(),
		icon_button { icon = "plug", size = "small", msg = "x" },
		icon_button { icon = "history", size = "small", msg = "x" },
		icon_button { icon = "square-pen", size = "small", msg = "x" },
	}
end
local function frame(width: number, height: number, ...: any): any
	return ui.column {
		width = width, height = height, shrink = false, gap = "none",
		style = { clip = true, background = "background", border = "all", border_color = "border", radius = 12 },
		...,
	}
end
local function box(id: string, placeholder: string, value: string?): any
	return ui.column { shrink = false, style = { padding = { 0, 16, 12, 16 } },
		chat_box { field = ui.input { id = id, placeholder = placeholder, value = value, grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } }, settings = { quiet "Claude", quiet "Ask First" } } }
end
local function idea(words: string): any
	return ui.button { words, small = true, variant = "outline", msg = "x" }
end
local function picture(color: string, width: number, height: number, radius: number?, over: any?): any
	return ui.column { width = width, height = height, shrink = false, style = { background = color, radius = radius or 8, clip = true }, over }
end

-- The chat beside the video: what was asked, a line back, what to say next.
local function chat(id: string, asked: string, said: { string }, nexts: { string }): any
	local lines, ideas = {}, {}
	for _, words in said do
		table.insert(lines, ui.text { words, wrap = true })
	end
	for _, words in nexts do
		table.insert(ideas, ui.row { idea(words) })
	end
	return ui.column {
		width = CHAT, shrink = false, gap = "none", style = { border = "left", border_color = "border" },
		ui.column { grow = true, style = { padding = { 14, 16 }, gap = 12 }, chat_prompt { text = asked }, table.unpack(lines) },
		ui.column { shrink = false, style = { padding = { 0, 16, 10, 16 }, gap = 6 }, table.unpack(ideas) },
		box(id, "Ask for a change"),
	}
end

local function play(at: string, length: string, ...: any): any
	return ui.row { shrink = false, align = "center", gap = "small", icon_button { icon = "play", msg = "x" }, ui.text { `{at} / {length}`, size = "small", tone = "muted" }, ui.spacer(), ... }
end
local function save(): any
	return ui.button { "Save video", icon = "download", small = true, variant = "primary", msg = "x" }
end
local function stage(...: any): any
	return ui.column { grow = true, gap = "normal", style = { padding = { 16, 20, 18, 20 } }, ... }
end
local ROOM = W - CHAT - 42
local function video(height: number, color: string): any
	return ui.row { shrink = false, justify = "center", picture(color, math.floor(height * 16 / 9), height, 10) }
end

-- A strip of the clip's frames with an end to drag on each side.
local function strip(): any
	local cells = {}
	for index = 1, 8 do
		table.insert(cells, picture(F[if index < 3 then 1 elseif index < 6 then 2 else 3], ROOM / 8, 58, 0))
	end
	local function grip(left: number): any
		return ui.row { float = { left = left, top = 0 }, width = 14, height = 62, align = "center", justify = "center", style = { background = "accent", radius = 5 }, ui.row { width = 2, height = 18, style = { background = "accent-foreground" } } }
	end
	return ui.row {
		width = ROOM, height = 62, shrink = false, gap = "none", align = "center", style = { radius = 8, clip = true }, ui.row { gap = "none", shrink = false, table.unpack(cells) },
		ui.row { float = { left = 0, top = 0 }, width = 120, height = 62, style = { background = "#000000a0" } },
		ui.row { float = { left = ROOM - 90, top = 0 }, width = 90, height = 62, style = { background = "#000000a0" } },
		grip(112), grip(ROOM - 96),
		ui.row { float = { left = 330, top = 0 }, width = 2, height = 62, style = { background = "#ffffff" } },
	}
end

local EDIT = [[{"version":1,"name":"Clip","fps":25,"width":1920,"height":1080,"sample_rate":48000,
"media":{"m1":{"path":"/a.mp4","name":"Recording","duration":60,"fps":25,"width":1920,"height":1080,"video":true,"audio":false},"m2":{"path":"/b.m4a","name":"Soft piano","duration":60,"video":false,"audio":true}},
"tracks":[
{"id":"T1","kind":"title","name":"Titles","clips":[{"id":"t1","start":0,"duration":4,"text":"Rent or buy?"},{"id":"t2","start":15.5,"duration":4.5,"text":"Made with Simple"}]},
{"id":"V1","kind":"video","name":"Video","clips":[{"id":"v1","name":"Ask","media":"m1","start":0,"in":2,"duration":5},{"id":"v2","name":"Drag the slider","media":"m1","start":5,"in":14,"duration":9},{"id":"v3","name":"The answer","media":"m1","start":14,"in":31,"duration":6}]},
{"id":"A1","kind":"audio","name":"Music","clips":[{"id":"a1","media":"m2","start":0,"in":0,"duration":20}]}],"markers":[]}]]

local function shot(color: string, name: string, length: string, on: boolean?): any
	return ui.column { width = (ROOM - 36) / 4, shrink = false, style = { gap = 6 },
		ui.column { shrink = false, style = { padding = 2, radius = 10, border = "all", border_color = if on then "accent" else "border" }, picture(color, (ROOM - 36) / 4 - 6, 106, 8) },
		ui.row { align = "center", ui.text { name, size = "small", weight = "medium", truncate = true }, ui.spacer(), small(length) } }
end

return {
	ask = "Simple starts small; ask about a video and it grows, with the video and a small editor",
	width = W, height = H,
	variants = {
		{ name = "Start", note = "Simple as it opens today. Nothing about video until you ask.", width = 680, height = 184,
			body = frame(680, 184, bar(), ui.column { grow = true, justify = "end", style = { padding = { 0, 20, 14, 20 } }, ui.row { gap = "small", idea "Plan a weekend trip", idea "Start a coding project", idea "Make a checklist" } },
				box("mockup-start", "What's the idea?", "Show me a video of the calculator you built")) },
		{ name = "Video", note = "The window grows: the video and one strip to trim it. For a single clip.", height = 720,
			body = frame(W, H, bar "A video of the calculator", ui.row { grow = true, gap = "none",
				stage(video(450, F[2]), strip(), play("0:06", "0:14", icon_button { icon = "pencil", tooltip = "Draw on this frame", msg = "x" }, icon_button { icon = "scissors", tooltip = "Cut here", msg = "x" }, save())),
				chat("mockup-a", "Show me a video of the calculator you built", { "Here it is, 14 seconds, recorded in the real app.", "Drag the ends to trim it, or tell me what to change." }, { "Make it 10 seconds", "Add a title" }) }) },
		{ name = "Timeline", note = "Cutaway's timeline under the video: shots, titles and music. For a clip with parts.",
			body = frame(W, H, bar "A video of the calculator", ui.row { grow = true, gap = "none",
				stage(video(390, F[2]),
					play("0:07", "0:20", icon_button { icon = "scissors", tooltip = "Cut here", msg = "x" }, icon_button { icon = "trash-2", tooltip = "Delete", msg = "x" }, icon_button { icon = "undo-2", tooltip = "Undo", msg = "x" }, save()),
					ui.column { grow = true, style = { radius = 8, clip = true, border = "all", border_color = "border" }, ui.tracks { id = "mockup-tracks", document = EDIT, playhead = 7, selected = { "v2" }, camera = { seq = 1, fit = true } } }),
				chat("mockup-b", "Add a title and soft music", { "Added “Rent or buy?” over the first shot and a quiet piano under it all.", "Every change is one Undo." }, { "Make the title bigger", "Fade the music out" }) }) },
		{ name = "Shots", note = "No timeline: a card per shot. Click one, then say what to do with it. Easiest, least precise.",
			body = frame(W, H, bar "A video of the calculator", ui.row { grow = true, gap = "none",
				stage(video(430, F[2]), play("0:07", "0:20", save()), ui.row { shrink = false, style = { gap = 12 }, shot(F[1], "Ask", "0:05"), shot(F[2], "Drag the slider", "0:09", true), shot(F[3], "The answer", "0:06"),
					ui.column { width = (ROOM - 36) / 4, height = 112, shrink = false, align = "center", justify = "center", msg = "x", style = { radius = 10, border = "all", border_color = "border" }, ui.icon { name = "plus", tone = "muted" }, small "Add a shot" } }),
				chat("mockup-c", "Cut it into a short demo", { "Three shots, 20 seconds.", "Click a shot and tell me what to change about it." }, { "Shorten this shot", "Swap the last two" }) }) },
	},
}
