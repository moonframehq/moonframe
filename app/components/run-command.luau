-- A command for the user to run themselves: an overlay with a shell where it
-- is already typed, waiting for Return. For what the app needs installed and
-- must not install behind their back. The host types only commands that a
-- native provider offers. The parent keeps `open` and hears how
-- it went.

local dialog = use "dialog"

type Props = {
	id: string?,
	open: boolean?,
	title: string,
	why: string?,
	command: string,
	verb: string?,
	step: string?,
	state: string?,
	dismiss: any,
	shell: any,
	exit: any,
	[number]: any,
}

return component {
	title = "Run Command",
	category = "Overlays",
	icon = "square-terminal",
	description = "An overlay with a terminal in which a command is already typed. Nothing runs until the user presses Return, and they see all it does.",
	when = "Have the user install what a native provider needs with the command it offers (`app.media.install.command`), instead of asking them to copy it. A command of your own is refused: show it as text to copy. For a yes or no use `confirm`; for a shell to work in use `terminal`.",
	props = {
		["id"] = "the shell's own id: another id is another shell, with the command typed again",
		["open"] = "show it; closed, what runs goes on",
		["title"] = "what it does",
		["why"] = "what to expect: how long, whether it asks for a password",
		["command"] = "the command, exactly as a native provider offers it (`app.media.install.command`); the host types no other",
		["verb"] = "what Return does, after \"Press Return to\" (default \"run it\")",
		["step"] = "muted text at the end, such as \"Step 1 of 2\"",
		["state"] = "`running`, `done` or `failed`, from what `shell` told; nothing before Return",
		["dismiss"] = "msg sent by the × and Close",
		["shell"] = "msg sent as the shell reports, as `ui.terminal`'s: `event = \"started\"`, then `\"finished\"` with `status`",
		["exit"] = "msg sent once as the shell exits",
	},
	styles = {
		[".run-command-shell"] = { background = "#17171a", color = "#e6e6ea", radius = 8 },
		[".run-command-close"] = {},
		[".run-command-key"] = { background = "accent", color = "accent-foreground", radius = 6, padding = { 2, 8 } },
	},
	example = {
		open = true,
		title = "Install FFmpeg",
		why = "The command is already typed for you. It takes a few minutes.",
		command = "brew install ffmpeg@7",
		verb = "install",
		dismiss = "close",
	},
	usage = [[local run_command = use "run-command"

run_command {
	id = "ffmpeg", open = state.installing, title = "Install FFmpeg",
	command = app.media.install.command, verb = "install",
	state = state.ran, dismiss = "close", shell = { ran = true },
}]],

	build = function(props: Props)
		local said = if props.state == "running"
			then ui.text { "Working. You can close this; it goes on.", tone = "muted" }
			elseif props.state == "done" then ui.text { "Done", weight = "medium" }
			elseif props.state == "failed" then ui.text { "It didn't work. The terminal says why.", tone = "danger" }
			else ui.row {
				align = "center", gap = "small",
				ui.text { "Press", weight = "medium" },
				ui.row { class = "run-command-key", ui.text { "Return ↩", size = "small", weight = "semibold" } },
				ui.text { `to {props.verb or "run it"}`, weight = "medium" },
			}
		return dialog {
			open = props.open, dismiss = props.dismiss, title = props.title, plain = true, hint = false, width = 620,
			props.why and ui.text { props.why, tone = "muted", wrap = true },
			-- The shell starts with the overlay, not with the page behind it.
			props.open and ui.column {
				height = 220, shrink = false, gap = "none",
				ui.terminal { id = props.id or "command", class = "run-command-shell", cwd = "~", draft = props.command, exit = props.exit, shell = props.shell },
			},
			ui.row {
				shrink = false, align = "center", gap = "normal",
				said, ui.spacer(),
				props.step and ui.text { props.step, size = "small", tone = "muted" },
				ui.row { class = "run-command-close", shrink = false, ui.button { "Close", small = true, variant = "ghost", msg = props.dismiss } },
			},
		}
	end,
}
