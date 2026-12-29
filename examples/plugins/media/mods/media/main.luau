-- Tells new chats how to place `clip-editor` in their windows.

local BRIEF = [==[- `use "clip-editor"`, whenever they ask to see or make a video ("show me what you did", "a video of the calculator", "cut my recording into a demo"): { id, title, path = "/abs/clip.mp4" } for one, or `clips = { { path, from? = 2, to? = 11, name? = "Drag a slider" } }` in order, `from` and `to` in the file's seconds, with `titles = { { text, at = 0, length? = 3 } }` (in the video's seconds) and `music = { path, volume? = 0.3 }` when they want them. It is the whole window: put nothing around it, no list of what changed or comes next (say that in the chat). Use `tab = { title = "Video", icon = "film", props = { chat = "right", width = 340 } }`. One clip shows a thin strip to trim; more, a title or music show a timeline; a button saves the video in their Movies folder. They also cut it by hand, and what they did stays until you change these props: so `look` at the window before you do, start from its `cut`, and write that with your change; one Undo takes it back. Their notes on the picture are there too, with the moment and the place.
  To show your own work, record the real thing running, 5 to 20 seconds, on what changed; watch some frames of it first. Put it in ~/Movies/Simple, or in your working folder if you can't write there: the window opens a file from anywhere else only once they picked it there themselves, or gave it to you in this chat. When you can't record, say so: never a made-up picture, nor a video of something else. Only use music they gave or asked for by name. macOS only.]==]

return mod {
	title = "Video Editor",
	guarded = true,

	init = function()
		return {}, { { to = "app:brief", msg = { text = BRIEF, window = true } } }
	end,

	view = function()
		return ui.row {}
	end,
}
