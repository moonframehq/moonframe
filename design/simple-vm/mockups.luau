-- Mockups for Sheprd VMs in Simple: a chat's agent runs something in a VM
-- (`sheprd vm`) and the user watches its screen live. Draw with Simple's look
-- (copy examples/simple/style.luau into an empty folder DIR):
--   moonframe --user DIR mockup page design/simple-vm/mockups.luau
local icon_button = use "icon-button"

local W, H = 1000, 560

local function line(vertical: boolean?): any
	return ui.row { width = if vertical then 1 else nil, height = if vertical then nil else 1, shrink = false, style = { background = "border" } }
end
local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end
local function lights(): any
	local function dot(color: string): any
		return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
	end
	return ui.row { gap = "small", shrink = false, align = "center", dot "#ff5f57", dot "#febc2e", dot "#28c840" }
end
local function dot(color: string, size: number?): any
	return ui.row { width = size or 8, height = size or 8, shrink = false, style = { background = color, radius = 999 } }
end

-- The top bar every variant shares: window buttons, the chat's title.
local function bar(title: string, extra: any?): any
	return ui.column {
		gap = "none", shrink = false,
		ui.row {
			height = 40, shrink = false, align = "center", gap = "small", style = { padding = { 0, 10, 0, 14 } },
			lights(), ui.spacer(), muted(title), ui.spacer(),
			extra,
			icon_button { icon = "history", size = "small", msg = "x" },
			icon_button { icon = "square-pen", size = "small", msg = "x" },
		},
		line(),
	}
end

local function window(body: any, width: number?): any
	return ui.column { width = width or W, height = H, gap = "none", style = { background = "background", border = "all", border_color = "border", radius = 12 }, body }
end

-- A stand-in for the VM's live frame: a guest desktop with a terminal and a
-- browser in it. The real one is a picture the host refreshes as the guest
-- draws (a VNC or screenshot stream into the image cache).
local DESK = "#25324a"
local function guest_terminal(lines: { string }, tiny: boolean?): any
	if tiny then
		local column: { any } = { grow = true, gap = "small", style = { background = "#101114", radius = 4, padding = 6 } }
		for i, text in lines do
			table.insert(column, ui.row { height = 3, width = math.min(#text * 3, 120), shrink = false, style = { radius = 2, background = if string.sub(text, 1, 1) == "$" then "#7ee78799" else "#d0d4da66" } })
		end
		return ui.column(column)
	end
	local column: { any } = {
		grow = true, gap = "none", style = { background = "#101114", radius = 6, border = "all", border_color = "#ffffff1f" },
		ui.row { height = 20, shrink = false, align = "center", style = { padding = { 0, 8 }, background = "#1d1f24" }, ui.text { "penso@vm-ubuntu: ~/moonframe", size = 10, style = { color = "#9aa0a6" } } },
	}
	local body: { any } = { gap = "none", style = { padding = { 6, 8 } } }
	for _, text in lines do
		table.insert(body, ui.text { text, size = 10, style = { color = if string.sub(text, 1, 1) == "$" then "#7ee787" else "#d0d4da" }, truncate = true })
	end
	table.insert(column, ui.column(body))
	return ui.column(column)
end
local LINES = {
	"$ curl -fsSL moonframe.app/install.sh | sh",
	"  fetched moonframe 0.42.1 (linux-x86_64)",
	"  installed to ~/.local/bin/moonframe",
	"$ moonframe --profile simple",
	"  window opened, 2560x1440 @ 60 Hz",
	"  loaded 14 mods in 38 ms",
	"$ █",
}
local function screen(small: boolean?, tiny: boolean?, desk: string?): any
	local guest_bar = ui.row {
		height = if small then 10 else 18, shrink = false, align = "center", style = { padding = { 0, 8 }, background = "#00000059" },
		not small and ui.text { "Activities", size = 10, style = { color = "#e6e6e6" } },
		ui.spacer(),
		not small and ui.text { "Dec 24  14:02", size = 10, style = { color = "#e6e6e6" } },
		ui.spacer(),
	}
	local app = ui.column {
		grow = true, gap = "none", style = { background = "#ffffff", radius = 6 },
		ui.row { height = 22, shrink = false, align = "center", gap = "small", style = { padding = { 0, 8 }, background = "#ededee" }, dot("#ff5f57", 7), dot("#febc2e", 7), dot("#28c840", 7), ui.text { "Simple", size = 10, style = { color = "#555" } } },
		ui.row { grow = true, gap = "none",
			ui.column { grow = true, style = { background = "#f4f4f5" } },
			ui.column { width = if small then 40 else 110, gap = "small", style = { padding = 8 },
				ui.row { height = 10, style = { background = "#e4e4e7", radius = 4 } },
				ui.row { height = 10, width = 60, style = { background = "#e4e4e7", radius = 4 } },
			},
		},
	}
	return ui.column {
		grow = true, gap = "none", style = { background = desk or DESK },
		guest_bar,
		ui.row { grow = true, gap = if small then "small" else "normal", style = { padding = if small then 6 else 14 },
			guest_terminal(LINES, tiny), not small and app,
		},
	}
end

-- The strip over a VM's screen: which VM, live or not, and who drives it.
local function vm_strip(name: string, driving: boolean?): any
	return ui.row {
		height = 36, shrink = false, align = "center", gap = "small", style = { padding = { 0, 8, 0, 12 } },
		ui.icon { name = "monitor", size = "small", tone = "muted" },
		ui.text { name, size = "small", weight = "medium" },
		ui.row { gap = "small", align = "center", shrink = false, style = { background = "#e5484d1f", radius = 999, padding = { 2, 8 } }, dot "#e5484d", ui.text { "Live", size = "small", style = { color = "#e5484d" } } },
		muted "Ubuntu 24.04 · 4 CPU · 8 GB",
		ui.spacer(),
		if driving
			then ui.button { "Give back to agent", icon = "bot", small = true, variant = "outline", msg = "x" }
			else ui.button { "Take control", icon = "mouse-pointer-2", small = true, variant = "outline", msg = "x" },
		icon_button { icon = "camera", size = "small", tooltip = "Screenshot into the chat", msg = "x" },
		icon_button { icon = "maximize-2", size = "small", tooltip = "Full window", msg = "x" },
		icon_button { icon = "power", size = "small", tooltip = "Release the VM", msg = "x" },
	}
end

local function bubble(text: string): any
	return ui.row { shrink = false, justify = "end", ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, ui.text { text, size = "small" } } }
end
local function step(icon: string, text: string, done: boolean?): any
	return ui.row { gap = "small", align = "center", shrink = false,
		ui.icon { name = (if done then "check" else icon) :: any, size = "small", tone = if done then "muted" else nil, spin = icon == "loader-circle" },
		ui.text { text, size = "small", tone = if done then "muted" else nil, truncate = true },
	}
end
local function composer(): any
	return ui.row {
		shrink = false, align = "center", style = { border = "all", border_color = "border", radius = 14, padding = { 10, 12 } },
		muted "Ask anything, or change this window", ui.spacer(), ui.icon { name = "arrow-up", size = "small", tone = "muted" },
	}
end
local function chat(width: number?, card: any?): any
	return ui.column {
		width = width, grow = width == nil, gap = "normal", style = { padding = 14 },
		ui.spacer(),
		bubble "Try the install script on a clean Ubuntu",
		ui.text { "Reserved a fresh VM. You can watch it on the left.", size = "small", wrap = true },
		card,
		ui.column { gap = "small", shrink = false,
			step("server", "Reserve vm-ubuntu", true),
			step("download", "Run install.sh", true),
			step("loader-circle", "Open Simple and look at it"),
		},
		composer(),
	}
end

-- A: the VM is the chat's window, as a map is for a trip.
local function as_window(driving: boolean?): any
	local left = ui.column {
		grow = true, gap = "none",
		vm_strip("vm-ubuntu", driving),
		line(),
		ui.column { grow = true, gap = "none", style = { padding = 10, background = "secondary" },
			ui.column { grow = true, gap = "none", style = { radius = 8, border = "all", border_color = if driving then "accent" else "border" }, screen() },
			driving and ui.row { shrink = false, justify = "center", style = { padding = { 6, 0, 0, 0 } }, muted "Your keys and clicks go to the VM · Esc twice to give them back" },
		},
	}
	return window(ui.column { grow = true, gap = "none", bar "Try the install script", ui.row { grow = true, gap = "none", left, line(true), chat(300) } })
end

-- B: a tab of the right panel, beside whatever the chat's window is.
local function as_tab(): any
	local function tab(text: string, on: boolean?, live: boolean?): any
		return ui.row { gap = "small", align = "center", shrink = false, style = { radius = 6, padding = { 3, 8 }, background = if on then "accent/15" else nil },
			live and dot "#e5484d", ui.text { text, size = "small", tone = if on then nil else "muted" } }
	end
	local panel = ui.column {
		width = 380, shrink = false, gap = "none", style = { background = "secondary/50" },
		ui.row { height = 36, shrink = false, align = "center", gap = "small", style = { padding = { 0, 8 } },
			tab "Notes", tab("vm-ubuntu", true, true), tab "Files", ui.spacer(), icon_button { icon = "plus", size = "small", msg = "x" } },
		line(),
		ui.column { height = 240, shrink = false, gap = "none", style = { margin = 10, radius = 8, border = "all", border_color = "border" }, screen(true) },
		ui.row { shrink = false, gap = "small", style = { padding = { 0, 10 } },
			ui.button { "Take control", icon = "mouse-pointer-2", small = true, variant = "outline", msg = "x" },
			ui.button { "Pop out", icon = "external-link", small = true, variant = "ghost", msg = "x" },
			ui.spacer(),
			icon_button { icon = "power", size = "small", msg = "x" },
		},
		ui.column { gap = "small", style = { padding = 10 },
			muted "vm-ubuntu · Ubuntu 24.04 · reserved 4 min ago",
			muted "Expires in 56 min · keep it",
		},
	}
	local files = ui.column { grow = true, align = "center", justify = "center", style = { background = "background" }, muted "This chat's window (the project's files)" }
	return window(ui.column { grow = true, gap = "none", bar("Try the install script", icon_button { icon = "panel-right", size = "small", active = true, msg = "x" }),
		ui.row { grow = true, gap = "none", chat(300), line(true), files, line(true), panel } })
end

-- C: a card in the chat itself, live while the agent works, still after.
local function in_chat(): any
	local card = ui.column {
		shrink = false, gap = "none", style = { radius = 10, border = "all", border_color = "border", background = "card" },
		ui.column { height = 250, shrink = false, gap = "none", style = { radius = 10 }, screen() },
		ui.row { height = 34, shrink = false, align = "center", gap = "small", style = { padding = { 0, 6, 0, 10 } },
			dot "#e5484d", ui.text { "vm-ubuntu", size = "small", weight = "medium" }, muted "live · 0:42",
			ui.spacer(),
			icon_button { icon = "mouse-pointer-2", size = "small", tooltip = "Take control", msg = "x" },
			icon_button { icon = "maximize-2", size = "small", tooltip = "Open large", msg = "x" },
		},
	}
	local column = ui.column {
		width = 640, shrink = false, gap = "normal", style = { padding = 16 },
		ui.spacer(),
		bubble "Try the install script on a clean Ubuntu",
		ui.text { "Reserved a fresh VM and ran the script. Simple is opening now:", size = "small", wrap = true },
		card,
		step("loader-circle", "Waiting for the first frame of Simple"),
		composer(),
	}
	return window(ui.column { grow = true, gap = "none", bar "Try the install script", ui.row { grow = true, justify = "center", gap = "none", column } })
end

-- D: an app of the activity bar, every VM the user has, live, one big.
local function vms_app(): any
	local function thumb(name: string, os: string, on: boolean?, state: string?, desk: string?): any
		return ui.column {
			shrink = false, gap = "small", style = { padding = 6, radius = 10, background = if on then "accent/15" else nil },
			ui.column { height = 96, shrink = false, gap = "none", style = { radius = 6, border = "all", border_color = if on then "accent" else "border" },
				if state == "off" then ui.column { grow = true, align = "center", justify = "center", style = { background = "secondary" }, ui.icon { name = "power", tone = "muted" } } else screen(true, true, desk) },
			ui.row { gap = "small", align = "center", shrink = false,
				dot(if state == "off" then "#98989f" else "#e5484d", 7), ui.text { name, size = "small", weight = "medium", truncate = true } },
			muted(os),
		}
	end
	local list = ui.column {
		width = 200, shrink = false, gap = "small", style = { padding = 10 },
		ui.row { shrink = false, align = "center", ui.text { "VMs", weight = "semibold" }, ui.spacer(), icon_button { icon = "plus", size = "small", tooltip = "Reserve a VM", msg = "x" } },
		thumb("vm-ubuntu", "Try the install script", true),
		thumb("mac-mini-2", "Borrowed · Release build", false, nil, "#5a3d6b"),
		thumb("vm-fedora", "Stopped 1 h ago", false, "off"),
	}
	local rail = ui.column { width = 48, shrink = false, gap = "small", align = "center", style = { padding = { 6, 0 } },
		icon_button { icon = "message-circle", msg = "x" }, icon_button { icon = "calendar", msg = "x" },
		icon_button { icon = "monitor", active = true, msg = "x" }, ui.spacer(), icon_button { icon = "settings", msg = "x" } }
	local main = ui.column { grow = true, gap = "none",
		vm_strip "vm-ubuntu", line(),
		ui.column { grow = true, gap = "none", style = { padding = 10, background = "secondary" },
			ui.column { grow = true, gap = "none", style = { radius = 8, border = "all", border_color = "border" }, screen() } },
		ui.row { height = 30, shrink = false, align = "center", gap = "small", style = { padding = { 0, 12 } },
			ui.icon { name = "message-circle", size = "small", tone = "muted" }, muted "Used by “Try the install script”", ui.spacer(), muted "expires in 56 min" },
	}
	return window(ui.column { grow = true, gap = "none", bar "VMs", ui.row { grow = true, gap = "none", rail, line(true), list, line(true), main } })
end

return {
	ask = "show a Sheprd VM live in Simple",
	width = W,
	height = H,
	variants = {
		{ name = "As the window", note = "The VM's screen is the chat's window, like a map for a trip. Biggest view; replaces whatever window the chat had.", body = as_window() },
		{ name = "Window, driving", note = "A after Take control: an accent frame, keys go to the guest, Esc twice hands them back to the agent.", body = as_window(true) },
		{ name = "Right panel tab", note = "A live tab beside the chat's own window (files here). Keeps the project in view; the screen is small, Pop out enlarges it.", body = as_tab() },
		{ name = "Card in the chat", note = "The screen streams inline where the agent talks about it, then freezes into a still. Reads as a story; scrolls away.", body = in_chat() },
		{ name = "VMs app", note = "An activity bar app with every VM reserved or borrowed, each live, and which chat uses it. One place to manage them; one hop from the chat.", body = vms_app() },
	},
}
